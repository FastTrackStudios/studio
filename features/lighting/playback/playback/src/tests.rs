use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn colour(name: &str) -> Content {
    Content::Palette {
        palette: PaletteRef {
            kind: PaletteKind::Colour,
            name: name.into(),
        },
    }
}

fn entry(id: u32, name: &str, content: Content) -> Entry {
    Entry {
        id: EntryId(id),
        name: name.into(),
        content,
        mode: Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    }
}

fn flash(id: u32, name: &str, content: Content) -> Entry {
    Entry {
        mode: Mode::Flash,
        ..entry(id, name, content)
    }
}

const WASH: ColumnId = ColumnId(1);
const HITS: ColumnId = ColumnId(2);
const LOOKS: ColumnId = ColumnId(3);
const ZONES: ColumnId = ColumnId(4);
const AUTO: ColumnId = ColumnId(5);

/// A wash colour column (Primary, Accent, OFF), a hits column (a white
/// flash), a looks column (walk-in, blackout releasing all), a pinned
/// zone (protected), the automation's buttons (protected).
fn desk() -> Desk {
    let mut desk = Desk::default();
    let wash = Column {
        entries: vec![
            entry(1, "Primary", colour("Primary")),
            entry(2, "Accent", colour("Accent")),
            entry(3, "OFF", Content::Off),
        ],
        ..Column::new(WASH, "Wash colour", Some(Target::Role("Wash".into())), Family::Colour)
    };
    let hits = Column {
        exclusive: Exclusive::Any,
        tier: Tier::Hit,
        entries: vec![flash(
            1,
            "White flash",
            Content::Palette {
                palette: PaletteRef {
                    kind: PaletteKind::Intensity,
                    name: "Full".into(),
                },
            },
        )],
        ..Column::new(HITS, "Hits", Some(Target::Role("Audience".into())), Family::Hit)
    };
    let looks = Column {
        entries: vec![
            entry(1, "Walk-in", Content::Scene { scene: "Walk-in".into() }),
            Entry {
                releases_all: true,
                ..entry(2, "Blackout", Content::Off)
            },
        ],
        ..Column::new(LOOKS, "Looks", None, Family::Look)
    };
    let zones = Column {
        tier: Tier::Pin,
        protected: true,
        exclusive: Exclusive::Any,
        entries: vec![entry(1, "Soloist", Content::Scene { scene: "Soloist".into() })],
        ..Column::new(ZONES, "Zones", None, Family::Special)
    };
    let auto = Column {
        protected: true,
        entries: vec![entry(1, "AUTO", Content::Nothing)],
        ..Column::new(AUTO, "Auto", None, Family::Auto)
    };
    for (index, column) in [wash, hits, looks, zones, auto].into_iter().enumerate() {
        desk = desk.apply(&DeskAction::AddColumn { column, index }).unwrap();
    }
    desk
}

fn hand() -> Owner {
    Owner::Hand { by: "JT".into() }
}

fn press(live: &Live, action: PlaybackAction, by: &Owner) -> Live {
    live.apply(&desk(), &action, by, 0.0)
        .unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

#[test]
fn a_column_holds_only_what_its_family_sets() {
    let desk = desk();
    let add = |column: ColumnId, content: Content| {
        desk.apply(&DeskAction::AddDeskEntry {
            column,
            entry: entry(9, "New", content),
            index: 9,
        })
    };
    assert!(add(WASH, colour("Secondary")).is_ok());
    let position = Content::Palette {
        palette: PaletteRef {
            kind: PaletteKind::Position,
            name: "Front".into(),
        },
    };
    assert_eq!(
        add(WASH, position.clone()),
        Err(PlaybackError::WrongContent {
            family: Family::Colour,
            what: "a Position palette".into()
        })
    );
    assert!(
        matches!(add(HITS, position), Err(PlaybackError::WrongContent { family: Family::Hit, .. })),
        "a hit holds no position"
    );
    assert!(
        matches!(
            add(WASH, Content::Scene { scene: "Walk-in".into() }),
            Err(PlaybackError::WrongContent { .. })
        ),
        "a scene belongs to looks and specials"
    );
    assert!(
        matches!(add(WASH, Content::Nothing), Err(PlaybackError::WrongContent { .. })),
        "only the automation's buttons hold nothing"
    );
    assert!(matches!(add(AUTO, Content::Off), Err(PlaybackError::WrongContent { .. })));
    assert!(add(ZONES, colour("Primary")).is_ok(), "a special holds anything");
    assert!(
        matches!(
            desk.apply(&DeskAction::SetColumn {
                id: WASH,
                fields: ColumnFields {
                    name: "Wash".into(),
                    target: None,
                    family: Family::Position,
                    exclusive: Exclusive::One,
                    tier: Tier::Look,
                    protected: false
                }
            }),
            Err(PlaybackError::WrongContent {
                family: Family::Position,
                ..
            })
        ),
        "a family its entries don't fit"
    );
}

#[test]
fn names_and_numbers_are_unique() {
    let desk = desk();
    assert_eq!(
        desk.apply(&DeskAction::AddColumn {
            column: Column::new(WASH, "Other", None, Family::Colour),
            index: 0
        }),
        Err(PlaybackError::ColumnTaken { column: 1 })
    );
    assert_eq!(
        desk.apply(&DeskAction::AddColumn {
            column: Column::new(ColumnId(9), "Hits", None, Family::Hit),
            index: 0
        }),
        Err(PlaybackError::DuplicateColumn { name: "Hits".into() })
    );
    assert_eq!(
        desk.apply(&DeskAction::AddColumn {
            column: Column::new(ColumnId(9), " ", None, Family::Hit),
            index: 0
        }),
        Err(PlaybackError::NoName)
    );
    assert_eq!(
        desk.apply(&DeskAction::AddDeskEntry {
            column: WASH,
            entry: entry(1, "Again", colour("Red")),
            index: 0
        }),
        Err(PlaybackError::EntryTaken { column: 1, entry: 1 })
    );
    assert_eq!(
        desk.apply(&DeskAction::AddDeskEntry {
            column: WASH,
            entry: entry(7, "Accent", colour("Red")),
            index: 0
        }),
        Err(PlaybackError::DuplicateEntry {
            column: 1,
            name: "Accent".into()
        })
    );
    assert_eq!(
        desk.apply(&DeskAction::AddDeskEntry {
            column: ColumnId(9),
            entry: entry(7, "Red", colour("Red")),
            index: 0
        }),
        Err(PlaybackError::UnknownColumn { column: 9 })
    );
    let twice = Column {
        entries: vec![entry(1, "A", colour("A")), entry(1, "B", colour("B"))],
        ..Column::new(ColumnId(9), "Twice", None, Family::Colour)
    };
    assert_eq!(
        desk.apply(&DeskAction::AddColumn { column: twice, index: 0 }),
        Err(PlaybackError::EntryTaken { column: 9, entry: 1 })
    );
}

#[test]
fn columns_and_entries_are_changed_moved_and_removed() {
    let desk = desk();
    let renamed = Entry {
        name: "Secondary".into(),
        ..entry(2, "Accent", colour("Secondary"))
    };
    let next = desk
        .apply(&DeskAction::SetDeskEntry {
            column: WASH,
            entry: renamed.clone(),
        })
        .unwrap();
    assert_eq!(next.column(WASH).unwrap().entries[1], renamed);
    assert_eq!(
        desk.apply(&DeskAction::SetDeskEntry {
            column: WASH,
            entry: entry(8, "X", colour("X"))
        }),
        Err(PlaybackError::UnknownEntry { column: 1, entry: 8 })
    );
    let moved = desk
        .apply(&DeskAction::MoveDeskEntry {
            column: WASH,
            entry: EntryId(3),
            index: 0,
        })
        .unwrap();
    assert_eq!(
        moved.column(WASH).unwrap().entries.iter().map(|e| e.id.0).collect::<Vec<_>>(),
        vec![3, 1, 2]
    );
    let gone = desk
        .apply(&DeskAction::RemoveDeskEntry {
            column: WASH,
            entry: EntryId(1),
        })
        .unwrap();
    assert_eq!(gone.column(WASH).unwrap().entries.len(), 2);
    let last = desk.apply(&DeskAction::MoveColumn { id: WASH, index: 99 }).unwrap();
    assert_eq!(last.columns.last().map(|c| c.id), Some(WASH));
    let fields = ColumnFields {
        name: "Front colour".into(),
        target: Some(Target::Group("Front".into())),
        family: Family::Colour,
        exclusive: Exclusive::One,
        tier: Tier::Look,
        protected: false,
    };
    let set = desk.apply(&DeskAction::SetColumn { id: WASH, fields }).unwrap();
    assert_eq!(
        (set.column(WASH).unwrap().name.as_str(), set.column(WASH).unwrap().target.clone()),
        ("Front colour", Some(Target::Group("Front".into())))
    );
    assert!(desk.apply(&DeskAction::RemoveColumn { id: WASH }).unwrap().column(WASH).is_none());
    assert_eq!(
        desk.apply(&DeskAction::RemoveColumn { id: ColumnId(9) }),
        Err(PlaybackError::UnknownColumn { column: 9 })
    );
}

#[test]
fn building_actions_make_the_desk_from_any_other() {
    let desk = desk();
    let rebuilt = desk.actions().iter().try_fold(Desk::default(), |d, a| d.apply(a)).unwrap();
    assert_eq!(rebuilt, desk);
    let other = desk.apply(&DeskAction::MoveColumn { id: LOOKS, index: 0 }).unwrap();
    assert_eq!(
        desk.actions_to(&other).iter().try_fold(desk.clone(), |d, a| d.apply(a)).unwrap(),
        other
    );
    assert_eq!(
        other
            .actions_to(&Desk::default())
            .iter()
            .try_fold(other.clone(), |d, a| d.apply(a))
            .unwrap(),
        Desk::default()
    );
}

#[test]
fn a_select_in_an_exclusive_column_releases_the_one_before_and_is_the_same_twice() {
    let live = press(
        &Live::default(),
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(1),
        },
        &Owner::Timeline,
    );
    let accent = press(
        &live,
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(2),
        },
        &hand(),
    );
    assert_eq!(accent.columns[&WASH].live, vec![EntryId(2)], "one live in an exclusive column");
    assert_eq!(accent.columns[&WASH].owner, hand(), "a hand's press takes the column");
    assert_eq!(
        press(
            &accent,
            PlaybackAction::SelectEntry {
                column: WASH,
                entry: EntryId(2)
            },
            &hand()
        ),
        accent,
        "the same press twice"
    );
    let zones = press(
        &press(
            &Live::default(),
            PlaybackAction::SelectEntry {
                column: ZONES,
                entry: EntryId(1),
            },
            &hand(),
        ),
        PlaybackAction::SelectEntry {
            column: ZONES,
            entry: EntryId(1),
        },
        &hand(),
    );
    assert_eq!(zones.columns[&ZONES].live, vec![EntryId(1)], "stacked once in a column of any");
    assert_eq!(
        Live::default().apply(
            &desk(),
            &PlaybackAction::SelectEntry {
                column: WASH,
                entry: EntryId(9)
            },
            &hand(),
            0.0
        ),
        Err(PlaybackError::UnknownEntry { column: 1, entry: 9 })
    );
    assert_eq!(
        Live::default().apply(
            &desk(),
            &PlaybackAction::SelectEntry {
                column: ColumnId(9),
                entry: EntryId(1)
            },
            &hand(),
            0.0
        ),
        Err(PlaybackError::UnknownColumn { column: 9 })
    );
}

#[test]
fn a_flash_is_held_never_selected_and_never_takes_the_column() {
    let live = press(
        &Live::default(),
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(1),
        },
        &Owner::Auto,
    );
    assert_eq!(
        live.apply(
            &desk(),
            &PlaybackAction::SelectEntry {
                column: HITS,
                entry: EntryId(1)
            },
            &hand(),
            0.0
        ),
        Err(PlaybackError::FlashSelected { column: 2, entry: 1 })
    );
    // A latching entry flashed (a busk one-shot) plays held, the column's owner untouched.
    let over = press(
        &live,
        PlaybackAction::FlashEntry {
            column: WASH,
            entry: EntryId(1),
            down: true,
        },
        &hand(),
    );
    assert_eq!(over.columns[&WASH].held, vec![EntryId(1)]);
    assert_eq!(over.columns[&WASH].owner, live.columns[&WASH].owner, "a flash takes no column");
    let held = press(
        &live,
        PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down: true,
        },
        &hand(),
    );
    assert_eq!(held.columns[&HITS].held, vec![EntryId(1)]);
    assert_eq!(held.columns[&HITS].owner, Owner::Timeline, "a flash doesn't change the owner");
    let up = press(
        &held,
        PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down: false,
        },
        &hand(),
    );
    assert!(!up.columns.contains_key(&HITS), "let go: nothing left of it");
}

#[test]
fn releasing_all_leaves_the_protected_and_a_blackout_releases_all() {
    let mut live = Live::default();
    for (column, entry) in [(WASH, 2), (ZONES, 1), (AUTO, 1)] {
        live = press(
            &live,
            PlaybackAction::SelectEntry {
                column,
                entry: EntryId(entry),
            },
            &hand(),
        );
    }
    let released = press(&live, PlaybackAction::ReleaseAll, &hand());
    assert!(!released.columns.contains_key(&WASH), "the wash released");
    assert_eq!(released.columns[&ZONES].live, vec![EntryId(1)], "a zone is protected");
    assert_eq!(released.columns[&AUTO].live, vec![EntryId(1)], "the automation's buttons too");
    let blackout = press(
        &live,
        PlaybackAction::SelectEntry {
            column: LOOKS,
            entry: EntryId(2),
        },
        &hand(),
    );
    assert!(!blackout.columns.contains_key(&WASH), "a look that releases all");
    assert_eq!(blackout.columns[&LOOKS].live, vec![EntryId(2)]);
    assert_eq!(blackout.columns[&ZONES].live, vec![EntryId(1)]);
}

#[test]
fn a_release_lets_go_of_the_lock_and_a_lock_holds() {
    let live = press(
        &Live::default(),
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(1),
        },
        &hand(),
    );
    let locked = press(&live, PlaybackAction::LockColumn { column: WASH, on: true }, &hand());
    assert!(locked.columns[&WASH].locked);
    let released = press(&locked, PlaybackAction::ReleaseColumn { column: WASH }, &hand());
    assert_eq!((released.columns[&WASH].live.len(), released.columns[&WASH].locked), (0, false));
    assert_eq!(
        live.apply(
            &desk(),
            &PlaybackAction::LockColumn {
                column: ColumnId(9),
                on: true
            },
            &hand(),
            0.0
        ),
        Err(PlaybackError::UnknownColumn { column: 9 })
    );
}

#[test]
fn a_parameter_is_set_within_its_range() {
    let live = press(
        &Live::default(),
        PlaybackAction::SetColumnParam {
            column: WASH,
            param: Param::Level,
            value: 0.4,
        },
        &hand(),
    );
    assert_eq!(live.columns[&WASH].params.level, 0.4);
    let half = press(
        &live,
        PlaybackAction::SetColumnParam {
            column: WASH,
            param: Param::Rate,
            value: 0.5,
        },
        &hand(),
    );
    assert_eq!((half.columns[&WASH].params.rate, half.columns[&WASH].params.level), (0.5, 0.4));
    for (param, value) in [
        (Param::Level, 1.5),
        (Param::Rate, 16.0),
        (Param::Size, -0.1),
        (Param::Phase, 400.0),
        (Param::Fade, f32::NAN),
    ] {
        assert!(
            matches!(
                live.apply(
                    &desk(),
                    &PlaybackAction::SetColumnParam {
                        column: WASH,
                        param,
                        value
                    },
                    &hand(),
                    0.0
                ),
                Err(PlaybackError::ParamOutOfRange { .. })
            ),
            "{param:?} {value}"
        );
    }
}

#[test]
fn the_automation_never_changes_a_pin() {
    for action in [
        PlaybackAction::SelectEntry {
            column: ZONES,
            entry: EntryId(1),
        },
        PlaybackAction::ReleaseColumn { column: ZONES },
        PlaybackAction::SetColumnParam {
            column: ZONES,
            param: Param::Level,
            value: 0.5,
        },
    ] {
        assert_eq!(
            Live::default().apply(&desk(), &action, &Owner::Auto, 0.0),
            Err(PlaybackError::PinnedColumn { column: 4 }),
            "{action:?}"
        );
        assert!(Live::default().apply(&desk(), &action, &hand(), 0.0).is_ok(), "a hand may");
    }
}

#[test]
fn the_actions_read_from_their_names() {
    let select: PlaybackAction = serde_json::from_value(serde_json::json!({ "action": "select_entry", "column": 1, "entry": 2 })).unwrap();
    assert_eq!(
        select,
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(2)
        }
    );
    let add: DeskAction = serde_json::from_value(serde_json::json!({
        "action": "add_desk_entry", "column": 1, "index": 0,
        "entry": { "id": 4, "name": "Secondary", "content": { "content": "palette", "palette": { "kind": "colour", "name": "Secondary" } } }
    }))
    .unwrap();
    assert!(matches!(add, DeskAction::AddDeskEntry { entry, .. } if entry.mode == Mode::Latch && !entry.releases_all));
    let _ = "x".to_string();
}

#[test]
fn a_press_takes_the_column_from_the_playhead_and_the_timeline_from_nowhere() {
    let by_hand = Live::default()
        .apply(
            &desk(),
            &PlaybackAction::SelectEntry {
                column: WASH,
                entry: EntryId(1),
            },
            &hand(),
            12.5,
        )
        .unwrap();
    assert_eq!(by_hand.columns[&WASH].since, Some(12.5));
    let by_timeline = Live::default()
        .apply(
            &desk(),
            &PlaybackAction::SelectEntry {
                column: WASH,
                entry: EntryId(1),
            },
            &Owner::Timeline,
            12.5,
        )
        .unwrap();
    assert_eq!(
        by_timeline.columns[&WASH].since, None,
        "the timeline holds nothing: its clips say when"
    );
    let all = by_hand.apply(&desk(), &PlaybackAction::ReleaseAll, &hand(), 20.0).unwrap();
    assert!(all.columns.get(&WASH).is_none_or(|state| state.since.is_none()));
}

fn tested(chan: fixture::ChanId, dimmer: f32) -> PlaybackAction {
    PlaybackAction::TestFixture {
        chan,
        values: vec![(fixture::Attribute::Dimmer, dimmer), (fixture::Attribute::Pan, 0.0)],
        raw: vec![(5, 200)],
    }
}

#[test]
fn a_fixture_under_test_is_held_at_what_the_last_press_said() {
    let held = Tests::default().apply(&tested(7, 1.0)).unwrap().apply(&tested(7, 0.5)).unwrap();
    let test = &held.fixtures[&7];
    assert_eq!(test.values, vec![(fixture::Attribute::Dimmer, 0.5), (fixture::Attribute::Pan, 0.0)]);
    assert_eq!(test.raw, vec![(5, 200)]);
}

#[test]
fn a_release_gives_one_fixture_back_or_every_one() {
    let held = Tests::default().apply(&tested(1, 1.0)).unwrap().apply(&tested(2, 1.0)).unwrap();
    let one = held.apply(&PlaybackAction::ReleaseTest { chan: Some(1) }).unwrap();
    assert_eq!(one.fixtures.keys().copied().collect::<Vec<_>>(), vec![2]);
    assert!(held.apply(&PlaybackAction::ReleaseTest { chan: None }).unwrap().fixtures.is_empty());
}

#[test]
fn a_test_value_that_isnt_a_number_is_refused() {
    let bad = PlaybackAction::TestFixture {
        chan: 3,
        values: vec![(fixture::Attribute::Zoom, f32::NAN)],
        raw: vec![],
    };
    assert!(matches!(
        Tests::default().apply(&bad),
        Err(PlaybackError::TestValue { chan: 3, .. })
    ));
}

#[test]
fn a_test_is_not_a_press_on_the_desk_and_a_press_is_not_a_test() {
    let live = Live::default();
    assert_eq!(
        live.apply(&desk(), &tested(1, 1.0), &Owner::Hand { by: "me".into() }, 0.0).unwrap(),
        live
    );
    let held = Tests::default().apply(&tested(1, 1.0)).unwrap();
    assert_eq!(held.apply(&PlaybackAction::ReleaseAll).unwrap(), held);
    assert!(Tests::tests(&tested(1, 1.0)) && !Tests::tests(&PlaybackAction::ReleaseAll));
}

#[test]
fn a_test_reads_from_its_name() {
    let press: PlaybackAction = serde_json::from_str(r#"{"action": "test_fixture", "chan": 4, "values": [["Dimmer", 1.0]]}"#).unwrap();
    assert_eq!(
        press,
        PlaybackAction::TestFixture {
            chan: 4,
            values: vec![(fixture::Attribute::Dimmer, 1.0)],
            raw: vec![]
        }
    );
    let release: PlaybackAction = serde_json::from_str(r#"{"action": "release_test"}"#).unwrap();
    assert_eq!(release, PlaybackAction::ReleaseTest { chan: None });
}

const SET: LookId = LookId(1);

/// The desk with a look "Set" (nothing recorded).
fn with_look() -> Desk {
    desk()
        .apply(&DeskAction::AddLook {
            look: Look::new(SET, "Set"),
            index: 0,
        })
        .unwrap()
}

fn cell(energy: u8, focus: Focus, wash: u32, level: f32) -> LookCell {
    LookCell {
        energy,
        focus,
        columns: vec![CellColumn {
            column: WASH,
            live: vec![EntryId(wash)],
            params: Params {
                level,
                ..Params::default()
            },
        }],
    }
}

#[test]
fn a_look_is_named_once_and_recorded_cell_by_cell() {
    let desk = with_look();
    assert_eq!(
        desk.apply(&DeskAction::AddLook {
            look: Look::new(LookId(2), "Set"),
            index: 9
        }),
        Err(PlaybackError::DuplicateLook { name: "Set".into() })
    );
    assert_eq!(
        desk.apply(&DeskAction::AddLook {
            look: Look::new(SET, "Other"),
            index: 9
        }),
        Err(PlaybackError::LookTaken { look: 1 })
    );
    assert_eq!(
        desk.apply(&DeskAction::RenameLook {
            look: SET,
            name: " ".into()
        }),
        Err(PlaybackError::NoName)
    );
    let recorded = desk
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(1, Focus::All, 1, 0.5),
        })
        .unwrap();
    let again = recorded
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(1, Focus::All, 2, 1.0),
        })
        .unwrap();
    assert_eq!(again.look(SET).unwrap().cells, vec![cell(1, Focus::All, 2, 1.0)], "recorded over");
    let cleared = again
        .apply(&DeskAction::ClearLookCell {
            look: SET,
            energy: 1,
            focus: Focus::All,
        })
        .unwrap();
    assert!(cleared.look(SET).unwrap().cells.is_empty());
    // A cell names this desk's latched entries, at one of its levels.
    assert_eq!(
        desk.apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(4, Focus::All, 1, 1.0)
        }),
        Err(PlaybackError::EnergyOutOfRange { energy: 4, levels: 4 })
    );
    assert_eq!(
        desk.apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(0, Focus::All, 9, 1.0)
        }),
        Err(PlaybackError::UnknownEntry { column: 1, entry: 9 })
    );
    let flashed = LookCell {
        energy: 0,
        focus: Focus::All,
        columns: vec![CellColumn {
            column: HITS,
            live: vec![EntryId(1)],
            params: Params::default(),
        }],
    };
    assert!(matches!(
        desk.apply(&DeskAction::RecordLookCell { look: SET, cell: flashed }),
        Err(PlaybackError::FlashSelected { .. })
    ));
    // Five levels: a fifth energy can be recorded.
    let five = desk
        .apply(&DeskAction::SetEnergies {
            names: ["Ambient", "Chill", "Standard", "Energetic", "Crazy"]
                .map(alloc::string::String::from)
                .to_vec(),
        })
        .unwrap();
    assert_eq!(five.energy_levels().len(), 5);
    assert!(
        five.apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(4, Focus::All, 1, 1.0)
        })
        .is_ok()
    );
    assert_eq!(
        desk.energy_levels(),
        ENERGIES.map(alloc::string::String::from).to_vec(),
        "the four until it names its own"
    );
    assert!(desk.apply(&DeskAction::RemoveLook { look: SET }).unwrap().looks.is_empty());
}

#[test]
fn focus_tweens_between_its_recorded_steps_too() {
    let steps = evenly(&ENERGIES.map(alloc::string::String::from));
    let desk = desk();
    let look = Look {
        cells: vec![cell(0, Focus::Ambient, 1, 0.2), cell(0, Focus::All, 1, 1.0)],
        ..Look::new(SET, "Set")
    };
    let level = |energy: f32, focus: f32| look.state(&steps, energy, focus, &desk).unwrap()[0].params.level;
    assert!((level(0.0, Focus::Ambient.at()) - 0.2).abs() < 1e-6, "recorded");
    assert!((level(0.0, 0.75) - 0.6).abs() < 1e-6, "Lead unrecorded: between Ambient and All");
    assert!((level(0.0, 0.0) - 0.2).abs() < 1e-6, "below the first recorded focus: it");
    assert!((level(1.0, 1.0) - 1.0).abs() < 1e-6, "past the last energy: it");
    assert_eq!(Focus::ALL.map(Focus::at), [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!(
        serde_json::from_value::<Focus>(serde_json::json!("band")).unwrap(),
        Focus::All,
        "a look recorded at two focuses reads"
    );
    assert!(Look::new(SET, "Empty").state(&steps, 0.5, 0.5, &desk).is_none());
}

#[test]
fn recalling_a_look_releases_the_rest_and_plays_its_cell() {
    let desk = with_look()
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(2, Focus::All, 2, 0.6),
        })
        .unwrap();
    let by = hand();
    let pressed = |live: &Live, action: PlaybackAction| live.apply(&desk, &action, &by, 4.0).unwrap();
    let soloist = pressed(
        &Live::default(),
        PlaybackAction::SelectEntry {
            column: ZONES,
            entry: EntryId(1),
        },
    );
    let walk_in = pressed(
        &soloist,
        PlaybackAction::SelectEntry {
            column: LOOKS,
            entry: EntryId(1),
        },
    );
    let recalled = pressed(
        &walk_in,
        PlaybackAction::RecallLook {
            look: SET,
            energy: 0.00,
            focus: Focus::Lead.at(),
            fade: None,
            keep: Vec::new(),
        },
    );
    assert!(!recalled.columns.contains_key(&LOOKS), "released");
    // Kept: an energy move leaves the busk's layer live, no frame without it.
    let kept = pressed(
        &walk_in,
        PlaybackAction::RecallLook {
            look: SET,
            energy: 0.00,
            focus: Focus::Lead.at(),
            fade: None,
            keep: vec![LOOKS],
        },
    );
    assert_eq!(kept.columns[&LOOKS].live, vec![EntryId(1)], "kept as it was");
    // A hit held down through it is still held, until it's let go.
    let flash = |live: &Live, down| {
        let flash = PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down,
        };
        pressed(live, flash)
    };
    let through = pressed(
        &flash(&walk_in, true),
        PlaybackAction::RecallLook {
            look: SET,
            energy: 0.00,
            focus: Focus::Lead.at(),
            fade: None,
            keep: Vec::new(),
        },
    );
    assert_eq!(through.columns[&HITS].held, vec![EntryId(1)]);
    assert!(flash(&through, false).columns.get(&HITS).is_none_or(|state| state.held.is_empty()));
    assert_eq!(kept.columns[&WASH].live, vec![EntryId(2)], "the look's cell plays all the same");
    assert_eq!(recalled.columns[&ZONES].live, vec![EntryId(1)], "a protected column stays");
    let wash = &recalled.columns[&WASH];
    assert_eq!(
        (wash.live.clone(), wash.params.level, wash.owner.clone(), wash.since),
        (vec![EntryId(2)], 0.6, by.clone(), Some(4.0))
    );
    // What's live records as the cell it came from.
    assert_eq!(
        recalled.record(&desk),
        vec![
            cell(2, Focus::All, 2, 0.6).columns[0].clone(),
            CellColumn {
                column: ZONES,
                live: vec![EntryId(1)],
                params: Params::default()
            }
        ]
    );
    assert_eq!(
        Live::default().apply(
            &desk,
            &PlaybackAction::RecallLook {
                look: LookId(9),
                energy: 0.00,
                focus: Focus::All.at(),
                fade: None,
                keep: Vec::new()
            },
            &by,
            0.0
        ),
        Err(PlaybackError::UnknownLook { look: 9 })
    );
    let empty = with_look();
    assert_eq!(
        Live::default().apply(
            &empty,
            &PlaybackAction::RecallLook {
                look: SET,
                energy: 0.00,
                focus: Focus::All.at(),
                fade: None,
                keep: Vec::new()
            },
            &by,
            0.0
        ),
        Err(PlaybackError::LookEmpty { look: 1 })
    );
    // A column gone since it was recorded plays without it.
    let gone = desk.apply(&DeskAction::RemoveColumn { id: WASH }).unwrap();
    assert!(
        Live::default()
            .apply(
                &gone,
                &PlaybackAction::RecallLook {
                    look: SET,
                    energy: 0.67,
                    focus: Focus::All.at(),
                    fade: None,
                    keep: Vec::new()
                },
                &by,
                0.0
            )
            .unwrap()
            .columns
            .is_empty()
    );
}

#[test]
fn a_desk_with_looks_is_made_by_its_own_actions_and_reads_as_saved() {
    let desk = with_look()
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(1, Focus::Lead, 1, 0.4),
        })
        .unwrap()
        .apply(&DeskAction::SetEnergies {
            names: ["Low", "High"].map(alloc::string::String::from).to_vec(),
        })
        .unwrap();
    let made = desk
        .actions()
        .iter()
        .try_fold(Desk::default(), |desk, action| desk.apply(action))
        .unwrap();
    assert_eq!(made, desk);
    // An old desk (columns only) reads with no looks.
    let old = serde_json::json!({ "columns": [] });
    assert_eq!(serde_json::from_value::<Desk>(old).unwrap(), Desk::default());
    let text = serde_json::to_value(&desk).unwrap();
    assert_eq!(serde_json::from_value::<Desk>(text).unwrap(), desk);
}

#[test]
fn a_looks_live_fx_are_tags_the_desk_selects_with_its_own_changes() {
    let tags = |all: &[&str]| all.iter().map(|t| alloc::string::String::from(*t)).collect::<Vec<_>>();
    let desk = with_look();
    assert_eq!(
        desk.fx_tags(None, FxKind::Stop),
        FxTags {
            any: tags(&["stop"]),
            not: vec![]
        },
        "a kind selects its own name until the desk says"
    );
    let desk = desk
        .apply(&DeskAction::SetLiveFx {
            kind: FxKind::Hit,
            tags: tags(&["hit", "bump"]),
        })
        .unwrap()
        .apply(&DeskAction::SetLookFx {
            look: SET,
            kind: FxKind::Hit,
            include: tags(&["snap", "hit"]),
            exclude: tags(&["strobe"]),
        })
        .unwrap()
        .apply(&DeskAction::SetEffectTags {
            effect: "sweep".into(),
            tags: tags(&["hit", "snap"]),
        })
        .unwrap();
    let in_look = desk.fx_tags(Some(SET), FxKind::Hit);
    assert_eq!(
        in_look,
        FxTags {
            any: tags(&["hit", "bump", "snap"]),
            not: tags(&["strobe"])
        }
    );
    assert!(in_look.selects(&tags(&["snap"])) && !in_look.selects(&tags(&["hit", "strobe"])) && !in_look.selects(&tags(&["swell"])));
    assert_eq!(desk.tags_of_effect("sweep"), tags(&["hit", "snap"]).as_slice());
    assert_eq!(
        desk.apply(&DeskAction::SetLookFx {
            look: LookId(9),
            kind: FxKind::Fill,
            include: vec![],
            exclude: vec![]
        }),
        Err(PlaybackError::UnknownLook { look: 9 })
    );
    let made = desk
        .actions()
        .iter()
        .try_fold(Desk::default(), |desk, action| desk.apply(action))
        .unwrap();
    assert_eq!(made, desk, "made by its own actions");
    let untagged = desk
        .apply(&DeskAction::SetEffectTags {
            effect: "sweep".into(),
            tags: vec![],
        })
        .unwrap();
    assert!(untagged.tags_of_effect("sweep").is_empty());
}

#[test]
fn colour_presets_are_kept_in_order_and_a_freeze_leaves_the_desk_as_it_is() {
    let desk = with_look();
    let presets = vec![
        ColourPreset {
            name: "Warm".into(),
            colours: vec!["Amber".into(), "Red".into()],
        },
        ColourPreset {
            name: "Cool".into(),
            colours: vec!["Blue".into()],
        },
    ];
    let preset_desk = desk.apply(&DeskAction::SetColourPresets { presets: presets.clone() }).unwrap();
    assert_eq!(preset_desk.presets, presets);
    assert_eq!(
        desk.apply(&DeskAction::SetColourPresets {
            presets: vec![ColourPreset {
                name: " ".into(),
                colours: vec![]
            }]
        }),
        Err(PlaybackError::NoName)
    );
    let made = preset_desk
        .actions()
        .iter()
        .try_fold(Desk::default(), |desk, action| desk.apply(action))
        .unwrap();
    assert_eq!(made, preset_desk);
    let live = press(
        &Live::default(),
        PlaybackAction::SelectEntry {
            column: WASH,
            entry: EntryId(1),
        },
        &hand(),
    );
    assert_eq!(press(&live, PlaybackAction::Freeze { level: Some(0.0) }, &hand()), live);
}

#[test]
fn a_look_recalled_with_a_fade_and_the_masters_set_in_range() {
    let desk = with_look()
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(1, Focus::All, 1, 1.0),
        })
        .unwrap();
    let faded = Live::default()
        .apply(
            &desk,
            &PlaybackAction::RecallLook {
                look: SET,
                energy: 0.33,
                focus: Focus::All.at(),
                fade: Some(2.0),
                keep: Vec::new(),
            },
            &hand(),
            0.0,
        )
        .unwrap();
    assert_eq!(faded.columns[&WASH].params.fade, 2.0, "the crossfade over the cell's own");
    assert!(
        Live::default()
            .apply(
                &desk,
                &PlaybackAction::RecallLook {
                    look: SET,
                    energy: 0.33,
                    focus: Focus::All.at(),
                    fade: Some(-1.0),
                    keep: Vec::new()
                },
                &hand(),
                0.0
            )
            .is_err()
    );
    let set = |live: &Live, intensity, fx_size, fx_speed| {
        live.apply(
            &desk,
            &PlaybackAction::SetMasters {
                intensity,
                fx_size,
                fx_speed,
            },
            &hand(),
            0.0,
        )
    };
    let half = set(&Live::default(), Some(0.5), None, Some(2.0)).unwrap();
    assert_eq!(
        half.masters,
        Masters {
            intensity: 0.5,
            fx_size: 1.0,
            fx_speed: 2.0
        },
        "each that's given"
    );
    assert!(set(&half, None, Some(1.5), None).is_err() && set(&half, None, None, Some(8.0)).is_err());
    assert_eq!(
        serde_json::to_value(Live::default()).unwrap(),
        serde_json::json!({ "columns": {} }),
        "full masters aren't written"
    );
}

fn step(id: u8, name: &str, at: f32) -> EnergyStep {
    EnergyStep { id, name: name.into(), at }
}

#[test]
fn a_looks_own_steps_place_its_cells_on_the_fader() {
    let desk = with_look();
    assert_eq!(
        desk.look_steps(desk.look(SET).unwrap()),
        evenly(&desk.energy_levels()),
        "the desk's levels until it names its own"
    );
    assert_eq!(
        evenly(&["a".into(), "b".into(), "c".into()])
            .iter()
            .map(|s| s.at)
            .collect::<Vec<_>>(),
        vec![0.2, 0.6, 1.0],
        "from the first step to full: 0 is dark"
    );
    let three = desk
        .apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: vec![step(7, "Low", 0.0), step(3, "Lift", 0.8), step(5, "Big", 1.0)],
        })
        .unwrap();
    assert_eq!(
        three
            .look_steps(three.look(SET).unwrap())
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["Low", "Lift", "Big"],
        "by place"
    );
    assert!(
        three
            .apply(&DeskAction::RecordLookCell {
                look: SET,
                cell: cell(3, Focus::All, 1, 1.0)
            })
            .is_ok()
    );
    assert!(matches!(
        three.apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(0, Focus::All, 1, 1.0)
        }),
        Err(PlaybackError::EnergyOutOfRange { .. })
    ));
    assert_eq!(
        desk.apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: vec![step(1, " ", 0.0)]
        }),
        Err(PlaybackError::NoName)
    );
    assert!(
        desk.apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: vec![step(1, "A", 1.5)]
        })
        .is_err()
    );
    assert!(
        desk.apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: vec![step(1, "A", 0.0), step(1, "B", 1.0)]
        })
        .is_err(),
        "a number once"
    );
    // A step taken away takes its cells.
    let recorded = three
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: cell(3, Focus::All, 1, 1.0),
        })
        .unwrap();
    let fewer = recorded
        .apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: vec![step(7, "Low", 0.0), step(5, "Big", 1.0)],
        })
        .unwrap();
    assert!(fewer.look(SET).unwrap().cells.is_empty());
}

#[test]
fn the_fader_tweens_between_the_recorded_steps_either_side() {
    let steps = vec![
        step(0, "Chill", 0.0),
        step(1, "Groove", 0.25),
        step(2, "Lift", 0.5),
        step(3, "Big", 0.75),
        step(4, "Crazy", 1.0),
    ];
    let look = Look {
        cells: vec![
            cell(0, Focus::All, 1, 0.2),
            cell(2, Focus::All, 1, 0.6),
            cell(4, Focus::All, 2, 1.0),
        ],
        ..Look::new(SET, "Set")
    };
    let span = look.span(&steps, 0.25, Focus::All).unwrap();
    assert_eq!(
        (span.lower.energy, span.upper.energy, span.t),
        (0, 2, 0.5),
        "Groove empty: between Chill and Lift"
    );
    let desk = desk();
    let between = tween(&span, &desk);
    assert_eq!(between[0].live, vec![EntryId(1)]);
    assert!((between[0].params.level - 0.4).abs() < 1e-6, "the same entry: its level between");
    // Different entries switch at the midpoint.
    let early = tween(&look.span(&steps, 0.6, Focus::All).unwrap(), &desk);
    let late = tween(&look.span(&steps, 0.9, Focus::All).unwrap(), &desk);
    assert_eq!((early[0].live.clone(), late[0].live.clone()), (vec![EntryId(1)], vec![EntryId(2)]));
    // Past the ends, the end; the other focus when this one has nothing.
    assert_eq!(look.span(&steps, 0.0, Focus::All).unwrap().lower.energy, 0);
    assert!(
        look.span(&steps, 1.0, Focus::Lead).is_none(),
        "a span is at one focus: Look::state goes between them"
    );
    assert!(Look::new(SET, "Empty").span(&steps, 0.5, Focus::All).is_none());
}

#[test]
fn a_column_one_side_only_fades_if_it_can_else_plays_to_the_midpoint() {
    let mut desk = desk();
    let fx = Column {
        entries: vec![entry(
            1,
            "Chase",
            Content::Palette {
                palette: PaletteRef {
                    kind: PaletteKind::Fx,
                    name: "Chase".into(),
                },
            },
        )],
        ..Column::new(ColumnId(9), "Wash FX", Some(Target::Role("Wash".into())), Family::Fx)
    };
    desk = desk.apply(&DeskAction::AddColumn { column: fx, index: 9 }).unwrap();
    let calm = cell(0, Focus::All, 1, 1.0);
    let wild = LookCell {
        columns: vec![
            cell(1, Focus::All, 1, 1.0).columns[0].clone(),
            CellColumn {
                column: ColumnId(9),
                live: vec![EntryId(1)],
                params: Params::default(),
            },
            CellColumn {
                column: LOOKS,
                live: vec![EntryId(1)],
                params: Params::default(),
            },
        ],
        ..cell(1, Focus::All, 1, 1.0)
    };
    let quarter = tween(
        &Span {
            lower: &calm,
            upper: &wild,
            t: 0.25,
        },
        &desk,
    );
    let fx_level = quarter.iter().find(|c| c.column == ColumnId(9)).map(|c| c.params.level);
    assert_eq!(fx_level, Some(0.25), "an effect fades in with the fader");
    assert!(!quarter.iter().any(|c| c.column == LOOKS), "a look column waits for the midpoint");
    assert!(
        tween(
            &Span {
                lower: &calm,
                upper: &wild,
                t: 0.5
            },
            &desk
        )
        .iter()
        .any(|c| c.column == LOOKS)
    );
    // Recalled between, the tween plays.
    let both = with_look_on(&desk, &[calm.clone(), wild.clone()]);
    // The desk's four levels, evenly from the first step (0.2) to 1: a
    // quarter of the way from the first to the second.
    let energy = crate::FIRST_STEP_AT + 0.25 * (1.0 - crate::FIRST_STEP_AT) / 3.0;
    let live = Live::default()
        .apply(
            &both,
            &PlaybackAction::RecallLook {
                look: SET,
                energy,
                focus: Focus::All.at(),
                fade: None,
                keep: Vec::new(),
            },
            &hand(),
            0.0,
        )
        .unwrap();
    assert!((live.columns[&ColumnId(9)].params.level - 0.25).abs() < 1e-5);
}

fn with_look_on(desk: &Desk, cells: &[LookCell]) -> Desk {
    let mut desk = desk
        .apply(&DeskAction::AddLook {
            look: Look::new(SET, "Set"),
            index: 0,
        })
        .unwrap();
    for cell in cells {
        desk = desk
            .apply(&DeskAction::RecordLookCell {
                look: SET,
                cell: cell.clone(),
            })
            .unwrap();
    }
    desk
}

/// The song's Ignition plan and cues are kept with the desk, made again by
/// its actions, and cleared by an empty one.
#[test]
fn a_songs_plan_and_cues_are_kept_with_the_desk() {
    let desk = with_look();
    let planned = desk
        .apply(&DeskAction::SetIgnitionPlan {
            plan: " {\"song\":\"s\"} ".into(),
        })
        .unwrap()
        .apply(&DeskAction::SetIgnitionCues {
            cues: "{\"cues\":[]}".into(),
        })
        .unwrap();
    assert_eq!(
        (planned.plan.as_str(), planned.cues.as_str()),
        ("{\"song\":\"s\"}", "{\"cues\":[]}")
    );
    let made = planned
        .actions()
        .iter()
        .try_fold(Desk::default(), |desk, action| desk.apply(action))
        .unwrap();
    assert_eq!(made, planned);
    assert!(
        planned
            .apply(&DeskAction::SetIgnitionPlan { plan: String::new() })
            .unwrap()
            .plan
            .is_empty()
    );
    assert!(
        !Desk {
            plan: "{}".into(),
            ..Desk::default()
        }
        .is_empty(),
        "a desk holding only a plan is kept"
    );
}

/// docs/ignition/concepts.md, "Energy": the fader is also the intensity.
/// Below the look's first step its intensities and effects fade to dark at
/// 0; from the first step on it plays as recorded. A colour stays.
#[test]
fn below_the_first_step_the_look_fades_to_dark() {
    let mut desk = desk();
    let fx = Column {
        entries: vec![entry(
            1,
            "Glow",
            Content::Palette {
                palette: PaletteRef {
                    kind: PaletteKind::Fx,
                    name: "Glow".into(),
                },
            },
        )],
        ..Column::new(ColumnId(9), "Back FX", Some(Target::Role("Back".into())), Family::Fx)
    };
    desk = desk.apply(&DeskAction::AddColumn { column: fx, index: 9 }).unwrap();
    let steps = vec![step(0, "Glow", 0.2), step(1, "Slam", 1.0)];
    let glow = LookCell {
        columns: vec![
            cell(0, Focus::All, 1, 1.0).columns[0].clone(),
            CellColumn {
                column: ColumnId(9),
                live: vec![EntryId(1)],
                params: Params {
                    level: 0.8,
                    ..Params::default()
                },
            },
        ],
        ..cell(0, Focus::All, 1, 1.0)
    };
    let look = Look {
        cells: vec![glow],
        steps: steps.clone(),
        ..Look::new(SET, "Set")
    };
    let fx_at = |energy: f32| {
        look.state(&steps, energy, 1.0, &desk)
            .unwrap()
            .iter()
            .find(|c| c.column == ColumnId(9))
            .map_or(-1.0, |c| c.params.level)
    };
    let colour_at = |energy: f32| {
        look.state(&steps, energy, 1.0, &desk)
            .unwrap()
            .iter()
            .find(|c| c.column == WASH)
            .map_or(-1.0, |c| c.params.level)
    };
    assert_eq!(fx_at(0.0), 0.0, "0 is dark");
    assert!((fx_at(0.1) - 0.4).abs() < 1e-6, "half the first step: half its level");
    assert!((fx_at(0.2) - 0.8).abs() < 1e-6, "at the first step: as recorded");
    assert!((fx_at(0.6) - 0.8).abs() < 1e-6, "above it: unchanged");
    assert!((colour_at(0.1) - 1.0).abs() < 1e-6, "a colour isn't an intensity");
    assert_eq!(intensity(&steps, 0.05), 0.25);
    assert_eq!(intensity(&[step(0, "Low", 0.0)], 0.0), 1.0, "a first step at 0: no fade");
    assert_eq!(intensity(&[], 0.0), 1.0);
    // Recalled at 0: the effect is there, dark.
    let on = with_look_on(&desk, &[])
        .apply(&DeskAction::SetLookSteps {
            look: SET,
            steps: steps.clone(),
        })
        .unwrap();
    let on = on
        .apply(&DeskAction::RecordLookCell {
            look: SET,
            cell: look.cells[0].clone(),
        })
        .unwrap();
    let live = Live::default()
        .apply(
            &on,
            &PlaybackAction::RecallLook {
                look: SET,
                energy: 0.0,
                focus: Focus::All.at(),
                fade: None,
                keep: Vec::new(),
            },
            &hand(),
            0.0,
        )
        .unwrap();
    assert_eq!(live.columns[&ColumnId(9)].params.level, 0.0);
}

/// Everything let go is the library's hits too: a strobe held on a pad ends
/// with BACK TO SONG and with a blackout that releases all.
#[test]
fn everything_let_go_ends_a_hit_that_is_held() {
    let hand = Owner::Hand { by: "JT".into() };
    let down = PlaybackAction::FlashEffect {
        column: HITS,
        effect: "strobe".into(),
        down: true,
    };
    let blackout = PlaybackAction::SelectEntry {
        column: LOOKS,
        entry: EntryId(2),
    };
    for press in [PlaybackAction::ReleaseAll, blackout] {
        let held = Live::default().apply(&desk(), &down, &hand, 1.0).unwrap();
        assert_eq!(held.columns[&HITS].effects.len(), 1);
        let after = held.apply(&desk(), &press, &hand, 2.0).unwrap();
        assert!(after.columns[&HITS].effects.is_empty(), "{press:?}");
        assert_eq!(after.columns[&HITS].released.len(), 1, "let go as a finger does: {press:?}");
    }
}

/// The next song's desk has other numbers: what's pressed stays pressed by
/// name, and what isn't there isn't something else.
#[test]
fn presses_go_onto_another_desk_by_name() {
    let mut black = Column::new(ColumnId(1), "Level", None, Family::Look);
    black.entries = vec![entry(5, "Glow", Content::Nothing), entry(6, "OFF", Content::Off)];
    let (mut moved, mut without) = (black.clone(), black.clone());
    moved.id = ColumnId(4);
    moved.entries = vec![entry(5, "OFF", Content::Off), entry(6, "Glow", Content::Nothing)];
    without.entries = vec![entry(6, "Full", Content::Nothing)];
    let desk = |column: &Column| Desk {
        columns: vec![column.clone()],
        ..Desk::default()
    };
    let mut live = Live {
        over_show: true,
        ..Live::default()
    };
    let state = ColumnState {
        live: vec![EntryId(6)],
        locked: true,
        since: Some(3.0),
        owner: hand(),
        ..ColumnState::default()
    };
    live.columns.insert(ColumnId(1), state.clone());

    let there = live.onto(&desk(&black), &desk(&moved));
    let as_it_was = ColumnState {
        live: vec![EntryId(5)],
        ..state
    };
    assert_eq!(there.columns, [(ColumnId(4), as_it_was)].into());
    assert!(there.over_show, "the hold is the room's");

    let gone = live.onto(&desk(&black), &desk(&without));
    let left = &gone.columns[&ColumnId(1)];
    assert!(left.live.is_empty() && !left.locked && left.owner == Owner::default(), "{left:?}");
    assert_eq!(live.onto(&desk(&black), &desk(&black)), live, "the same desk changes nothing");

    // Two groups' columns, alike but for their names, the other way round.
    let level = |id: u32, name: &str| Column {
        id: ColumnId(id),
        name: name.into(),
        ..black.clone()
    };
    let two = |columns: Vec<Column>| Desk {
        columns,
        ..Desk::default()
    };
    let swapped = live.onto(
        &two(vec![level(1, "Front"), level(7, "Back")]),
        &two(vec![level(1, "Back"), level(7, "Front")]),
    );
    assert_eq!(
        swapped.columns.keys().copied().collect::<Vec<_>>(),
        [ColumnId(7)],
        "still the front"
    );

    let mut renamed = black.clone();
    renamed.entries[1].name = "Dark".into();
    assert_eq!(live.onto(&desk(&black), &desk(&renamed)), live, "renamed while it's held");
}
