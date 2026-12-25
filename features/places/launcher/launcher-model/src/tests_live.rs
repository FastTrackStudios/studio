//! The live busk: looks at an energy and focus, GO MODE, live FX by tags,
//! stops, the ending, the slide-to-lock gesture, the Macros page's paging,
//! what the desk is asked.

use crate::busk::{Busk, BuskPress, Change, Drive, Focus, GoMode, Hold, STOP_LOW, TimeScale};
use crate::desk::{DeskColumn, DeskEntry, DeskParam, DeskPress, Family, FxRun, PhoneDesk, Whose};
use crate::live_fx::{FxItem, FxKind, HitType, Hits, Tagged};

fn playing(look: &str) -> Busk {
    let mut busk = Busk::default();
    busk.press(BuskPress::Change {
        change: Change::Look(Some(look.into())),
        at: 0.0,
    });
    busk
}

fn look_at(energy: f32, focus: f32) -> Drive {
    Drive::Look {
        look: "Verse".into(),
        energy,
        focus,
        fade: 0.0,
    }
}

fn tagged(name: &str, tags: &[&str]) -> Tagged {
    Tagged {
        item: FxItem::Entry(name.into()),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    }
}

#[test]
fn a_look_plays_at_the_energy_and_focus_moved() {
    let mut busk = Busk::default();
    busk.press(BuskPress::Hold(Hold::WalkIn));
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Look(Some("Verse".into())),
            at: 0.0
        }),
        vec![Drive::HoldOff { hold: Hold::WalkIn }, look_at(1.0 / 3.0, 1.0)],
        "the walk-in let go (its columns alone), then the look"
    );
    assert_eq!(busk.hold, None, "playing a look lets the walk-in go");
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(3.0 / 3.0),
            at: 0.0
        }),
        vec![look_at(3.0 / 3.0, 1.0)]
    );
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Focus(0.75),
            at: 0.0
        }),
        vec![look_at(3.0 / 3.0, 0.75)]
    );
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(3.0 / 3.0),
            at: 0.0
        }),
        vec![],
        "the same energy: nothing"
    );
    // Under a hold, the look waits for it to be let go.
    busk.press(BuskPress::Hold(Hold::BlackOut));
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(0.0 / 3.0),
            at: 0.0
        }),
        vec![]
    );
    assert_eq!(
        busk.press(BuskPress::Hold(Hold::BlackOut)),
        vec![Drive::HoldOff { hold: Hold::BlackOut }, look_at(0.0 / 3.0, 0.75)]
    );
}

#[test]
fn queued_state_waits_for_go_while_realtime_presses_act_now() {
    let mut busk = playing("Verse");
    busk.press(BuskPress::GoMode);
    busk.press(BuskPress::GoMode);
    assert_eq!(busk.go, GoMode::Queued);
    let pick = DeskPress::Select { column: 4, entry: 7 };
    for change in [
        Change::Look(Some("Chorus".into())),
        Change::Energy(3.0 / 3.0),
        Change::Focus(0.75),
        Change::Preset(1),
        Change::NextColour,
        Change::Desk(vec![pick]),
    ] {
        assert_eq!(busk.press(BuskPress::Change { change, at: 0.0 }), vec![], "kept");
    }
    assert_eq!(
        (busk.pending.count(), busk.pending.selects(4, 7), busk.energy),
        (6, true, 1.0 / 3.0),
        "shown as pending; nothing live changed"
    );
    // The realtime layer works on what's live meanwhile.
    let hit = busk.press(BuskPress::Hit {
        item: Some(tagged("White", &["hit"])),
        at: 10.0,
    });
    assert_eq!(
        hit,
        vec![Drive::Hit {
            item: FxItem::Entry("White".into()),
            down: true
        }]
    );
    assert_eq!(busk.press(BuskPress::Time(TimeScale::Half)), vec![Drive::Speed(0.5)]);
    let landed = busk.press(BuskPress::Go);
    assert_eq!(
        landed,
        vec![
            Drive::Look {
                look: "Chorus".into(),
                energy: 1.0,
                focus: 0.75,
                fade: 0.0
            },
            Drive::Colour { preset: 1, colour: 0 },
            Drive::Colour { preset: 1, colour: 1 },
            Drive::Desk(vec![pick]),
        ],
        "the look once, at the energy and focus left"
    );
    assert!(busk.pending.is_empty());
    // Cleared, nothing lands.
    busk.press(BuskPress::Change {
        change: Change::Energy(0.0 / 3.0),
        at: 0.0,
    });
    busk.press(BuskPress::ClearPending);
    assert_eq!(busk.press(BuskPress::Go), vec![]);
}

#[test]
fn next_beat_lands_on_the_downbeat_and_now_without_a_tempo() {
    let mut busk = playing("Verse");
    busk.go = GoMode::NextBeat;
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(2.0 / 3.0),
            at: 100.0
        }),
        vec![look_at(2.0 / 3.0, 1.0)],
        "no tempo: at once"
    );
    for at in [0.0, 500.0, 1_000.0] {
        busk.press(BuskPress::Tap(at));
    }
    assert_eq!(busk.next_downbeat(1_100.0), Some(3_000.0), "a bar of four at 120 from the last tap");
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(3.0 / 3.0),
            at: 1_100.0
        }),
        vec![]
    );
    assert_eq!(busk.tick(2_999.0), vec![]);
    assert_eq!(busk.tick(3_000.0), vec![look_at(3.0 / 3.0, 1.0)]);
}

#[test]
fn letting_a_fill_go_lands_whats_queued() {
    let mut busk = playing("Verse");
    busk.go = GoMode::Queued;
    busk.press(BuskPress::Change {
        change: Change::Energy(3.0 / 3.0),
        at: 0.0,
    });
    let strobe = FxItem::Entry("Strobe".into());
    assert_eq!(
        busk.press(BuskPress::Fill(Some(strobe.clone()))),
        vec![Drive::Fill {
            item: strobe.clone(),
            down: true
        }]
    );
    assert_eq!(
        busk.press(BuskPress::Fill(None)),
        vec![Drive::Fill { item: strobe, down: false }, look_at(3.0 / 3.0, 1.0)],
        "the queued energy"
    );
    // Nothing queued: the look plays again, as the fill covered it.
    busk.press(BuskPress::Fill(Some(FxItem::Entry("Chase".into()))));
    assert_eq!(busk.press(BuskPress::Fill(None)).last(), Some(&look_at(3.0 / 3.0, 1.0)));
}

#[test]
fn a_build_runs_over_its_length_until_the_fader_takes_it() {
    let mut busk = playing("Verse");
    busk.go = GoMode::Queued;
    busk.press(BuskPress::Change {
        change: Change::Energy(3.0 / 3.0),
        at: 0.0,
    });
    let rise = FxItem::Entry("Rise".into());
    busk.press(BuskPress::BuildLength(Some(2.0)));
    assert_eq!(
        busk.press(BuskPress::Build {
            item: rise.clone(),
            at: 0.0
        }),
        vec![Drive::Build {
            item: rise.clone(),
            strength: 0.0
        }]
    );
    // Two bars at 120: four seconds.
    assert_eq!(
        busk.tick(2_000.0),
        vec![Drive::Build {
            item: rise.clone(),
            strength: 0.5
        }]
    );
    assert_eq!(
        busk.tick(4_000.0),
        vec![
            Drive::Build {
                item: rise.clone(),
                strength: 1.0
            },
            Drive::BuildEnd { item: rise.clone() },
            look_at(3.0 / 3.0, 1.0)
        ],
        "full: it ends, the queue lands"
    );
    // Grabbed while it runs, the fader has it.
    busk.press(BuskPress::Build {
        item: rise.clone(),
        at: 10_000.0,
    });
    assert_eq!(
        busk.press(BuskPress::BuildFader(0.3)),
        vec![Drive::Build {
            item: rise.clone(),
            strength: 0.3
        }]
    );
    assert_eq!(busk.tick(20_000.0), vec![], "no longer on its own");
    assert_eq!(
        busk.press(BuskPress::BuildEnd),
        vec![Drive::BuildEnd { item: rise }, look_at(3.0 / 3.0, 1.0)]
    );
}

#[test]
fn hits_in_a_run_change_type_and_never_repeat_when_they_can() {
    let palette = vec![
        tagged("White flash", &["hit"]),
        tagged("Red bump", &["hit"]),
        tagged("Blinder pop", &["hit", "big"]),
        tagged("Strobe stab", &["hit"]),
    ];
    assert_eq!(HitType::of(&palette[2]), HitType::Blinder);
    assert_eq!(HitType::of(&tagged("Pop", &["hit", "colour"])), HitType::Colour, "tags first");
    let mut hits = Hits::default();
    assert!(!hits.related(0.0));
    hits.played(palette[0].item.clone(), 0.0, &palette);
    // Soon after: a run. Not white again, whatever the roll.
    for roll in [0.0, 0.3, 0.6, 0.99] {
        let next = hits.next(&palette, 500.0, roll, false).unwrap();
        assert_ne!(HitType::named(next.name()), HitType::White, "{roll}");
    }
    hits.played(palette[1].item.clone(), 500.0, &palette);
    let third = hits.next(&palette, 900.0, 0.0, false).unwrap();
    assert!(
        third != palette[0].item && third != palette[1].item,
        "none of the last two in a run"
    );
    // At the same spacing (a rhythm) too, though slower than a run.
    let mut rhythm = Hits::default();
    rhythm.played(palette[0].item.clone(), 0.0, &palette);
    rhythm.played(palette[1].item.clone(), 2_000.0, &palette);
    assert!(rhythm.related(4_100.0) && !rhythm.related(6_000.0));
    // Apart: anything but the last.
    for roll in [0.0, 0.5, 0.99] {
        assert_ne!(rhythm.next(&palette, 9_000.0, roll, false), Some(palette[1].item.clone()));
    }
    let only = vec![palette[0].clone()];
    assert_eq!(
        hits.next(&only, 600.0, 0.5, false),
        Some(palette[0].item.clone()),
        "one hit: it, again"
    );
    assert_eq!(
        crate::live_fx::pick(&palette[..3], &[], 0.6, true),
        Some(palette[2].item.clone()),
        "big twice as likely"
    );
}

#[test]
fn stop_plays_its_effect_then_settles_low_until_let_go() {
    let mut busk = playing("Verse");
    let halt = tagged("Halt", &["stop"]);
    let item = halt.item.clone();
    assert_eq!(
        busk.press(BuskPress::Stop { item: Some(halt), at: 0.0 }),
        vec![Drive::Hit {
            item: item.clone(),
            down: true
        }]
    );
    assert_eq!(
        busk.tick(600.0),
        vec![Drive::Hit {
            item: item.clone(),
            down: false
        }],
        "a beat at 120, and no less than a hit plays for"
    );
    assert_eq!(
        busk.tick(720.0),
        vec![Drive::Freeze(Some(STOP_LOW))],
        "low, once the look is back under it"
    );
    assert_eq!(
        busk.press(BuskPress::Stop { item: None, at: 3_000.0 }),
        vec![Drive::Freeze(None)],
        "the look as it was"
    );
    // Let go early: the effect let go too, nothing settles after.
    busk.press(BuskPress::Stop {
        item: Some(tagged("Drop", &["stop"])),
        at: 5_000.0,
    });
    assert_eq!(
        busk.press(BuskPress::Stop { item: None, at: 5_100.0 }),
        vec![
            Drive::Hit {
                item: FxItem::Entry("Drop".into()),
                down: false
            },
            Drive::Freeze(None)
        ]
    );
    assert_eq!(busk.tick(9_000.0), vec![]);
}

#[test]
fn stop_groove_freezes_and_rings_down() {
    let mut busk = playing("Verse");
    assert_eq!(
        busk.press(BuskPress::Groove { down: true, at: 0.0 }),
        vec![Drive::Freeze(Some(1.0))]
    );
    let level = |drives: Vec<Drive>| match drives.as_slice() {
        [Drive::Freeze(Some(level))] => *level,
        other => panic!("{other:?}"),
    };
    let (soon, later, long) = (level(busk.tick(500.0)), level(busk.tick(2_000.0)), level(busk.tick(60_000.0)));
    assert!(
        1.0 > soon && soon > later && later > long && (long - crate::busk::GROOVE_SUSTAIN).abs() < 0.01,
        "{soon} {later} {long}"
    );
    assert_eq!(
        busk.press(BuskPress::Groove { down: false, at: 61_000.0 }),
        vec![Drive::Freeze(None)]
    );
    assert_eq!(busk.tick(62_000.0), vec![]);
}

/// Play lets go of a freeze in the engine (`let_freeze_go_on_play`): the
/// busk lets go of STOP and STOP GROOVE with it, so the Console shows them
/// released and nothing freezes the stage again after Play.
#[test]
fn play_lets_go_of_stop_and_stop_groove() {
    let mut busk = playing("Verse");
    let halt = tagged("Halt", &["stop"]);
    let item = halt.item.clone();
    busk.press(BuskPress::Stop { item: Some(halt), at: 0.0 });
    assert!(busk.freezing() && crate::console::Action::Stop.running(&busk), "STOP lit");
    // Play before the effect's end and the settle: both called off.
    assert_eq!(
        busk.transport_started(),
        vec![Drive::Hit { item, down: false }, Drive::Freeze(None)]
    );
    assert!(
        !busk.freezing() && !crate::console::Action::Stop.running(&busk),
        "STOP shown released"
    );
    assert_eq!(busk.tick(5_000.0), vec![], "no settle freezes the stage after Play");
    // STOP GROOVE: its ring stops.
    busk.press(BuskPress::Groove { down: true, at: 6_000.0 });
    assert_eq!(busk.transport_started(), vec![Drive::Freeze(None)]);
    assert!(!crate::console::Action::Groove.running(&busk), "STOP GROOVE shown released");
    assert_eq!(busk.tick(7_000.0), vec![], "the ring doesn't freeze it again");
    assert_eq!(busk.transport_started(), vec![], "nothing held, nothing to do");
}

#[test]
fn an_ending_tapped_is_the_whole_end() {
    let mut busk = playing("Verse");
    let swell = FxItem::Entry("Swell".into());
    let last = tagged("Big white", &["final"]);
    busk.press(BuskPress::EndingDown {
        swell: Some(swell.clone()),
        final_hit: None,
        at: 0.0,
    });
    let tap = busk.press(BuskPress::EndingUp {
        final_hit: Some(last.clone()),
        at: 100.0,
    });
    assert_eq!(
        tap,
        vec![
            Drive::BuildEnd { item: swell },
            Drive::Hit {
                item: last.item.clone(),
                down: true
            }
        ]
    );
    assert_eq!(
        busk.tick(1_100.0),
        vec![
            Drive::Hit {
                item: last.item.clone(),
                down: false
            },
            Drive::Hold {
                hold: Hold::BlackOut,
                fade: 0.0
            }
        ],
        "two beats on"
    );
    assert_eq!(
        busk.tick(3_100.0),
        vec![
            Drive::HoldOff { hold: Hold::BlackOut },
            Drive::Hold {
                hold: Hold::WalkIn,
                fade: 2.0
            }
        ],
        "dark four beats, the walk-in up over four"
    );
    assert_eq!((busk.hold, busk.ending_on()), (Some(Hold::WalkIn), false));
}

#[test]
fn an_ending_held_swells_crashes_and_goes_on_until_let_go() {
    let mut busk = playing("Verse");
    let swell = FxItem::Entry("Swell".into());
    let crash = tagged("Crash", &["final"]);
    assert_eq!(
        busk.press(BuskPress::EndingDown {
            swell: Some(swell.clone()),
            final_hit: Some(crash.clone()),
            at: 0.0
        }),
        [0.0, 0.5].map(|strength| Drive::Build {
            item: swell.clone(),
            strength
        }),
        "started, then brought up"
    );
    assert!(busk.ending_on());
    assert_eq!(
        busk.press(BuskPress::Swell(1.0)),
        vec![Drive::Build {
            item: swell.clone(),
            strength: 1.0
        }],
        "crazy"
    );
    assert_eq!(
        busk.press(BuskPress::Swell(0.1)),
        vec![Drive::Build {
            item: swell.clone(),
            strength: 0.1
        }],
        "dies down"
    );
    // Let go, and pressed again within the window: a crash, the swell on.
    assert_eq!(
        busk.press(BuskPress::EndingUp {
            final_hit: None,
            at: 2_000.0
        }),
        vec![]
    );
    assert_eq!(
        busk.press(BuskPress::EndingDown {
            swell: Some(swell.clone()),
            final_hit: Some(crash.clone()),
            at: 2_200.0
        }),
        vec![Drive::Hit {
            item: crash.item.clone(),
            down: true
        }]
    );
    assert_eq!(
        busk.tick(2_700.0),
        vec![Drive::Hit {
            item: crash.item.clone(),
            down: false
        }],
        "the crash a beat"
    );
    // Let go for good: the end after the window.
    busk.press(BuskPress::EndingUp {
        final_hit: None,
        at: 5_000.0,
    });
    assert_eq!(busk.tick(5_300.0), vec![]);
    assert_eq!(
        busk.tick(5_400.0),
        vec![
            Drive::BuildEnd { item: swell },
            Drive::Hold {
                hold: Hold::BlackOut,
                fade: 0.0
            }
        ]
    );
    assert_eq!(
        busk.tick(7_400.0),
        vec![
            Drive::HoldOff { hold: Hold::BlackOut },
            Drive::Hold {
                hold: Hold::WalkIn,
                fade: 2.0
            }
        ]
    );
}

#[test]
fn a_hold_button_is_momentary_a_tap_or_slid_up_to_lock() {
    use crate::gesture::{Gesture, LOCK_DISTANCE, Release};
    let down = Gesture::down(400.0, 0.0);
    assert_eq!(down.up(100.0), Release::Tap, "short and still");
    assert_eq!(down.up(1_000.0), Release::End, "held, let go");
    let slid = down.moved(400.0 - LOCK_DISTANCE);
    assert!((slid.toward_lock(400.0 - LOCK_DISTANCE) - 1.0).abs() < 1e-9);
    assert_eq!(slid.up(1_000.0), Release::Lock, "slid past the mark");
    assert_eq!(slid.up(50.0), Release::Lock, "even quickly");
    assert_eq!(slid.moved(390.0).up(1_000.0), Release::End, "slid back under it");
    assert!((down.toward_lock(368.0) - 0.5).abs() < 1e-9);
    assert_eq!(Gesture::Locked.up(0.0), Release::End, "LET GO ends a locked one");
}

#[test]
fn the_macros_rows_page_left_and_right() {
    use crate::macros::{page_of, pages, step};
    assert_eq!((pages(0, 4), pages(4, 4), pages(9, 4)), (1, 1, 3));
    assert_eq!(page_of(0, 9, 4), 0..4);
    assert_eq!(page_of(2, 9, 4), 8..9);
    assert_eq!(page_of(7, 9, 4), 8..9, "held at the last");
    assert_eq!((step(0, -1, 9, 4), step(1, 1, 9, 4), step(2, 1, 9, 4)), (0, 2, 2));
}

#[test]
fn a_looks_steps_place_its_cells_on_the_fader_and_edit_evenly() {
    use crate::looks::{Cell, PhoneLook, Step, evenly};
    let names: Vec<String> = ["Chill", "Groove", "Lift", "Big", "Crazy"]
        .iter()
        .map(|n| (*n).to_owned())
        .collect();
    let look = PhoneLook {
        id: 1,
        name: "Verse".into(),
        steps: evenly(&names),
        recorded: vec![(0, Focus::All), (2, Focus::All), (4, Focus::Lead)],
        fx: vec![],
    };
    let at = |steps: &[Step]| steps.iter().map(|s| (s.id, (s.at * 1000.0).round() / 1000.0)).collect::<Vec<_>>();
    assert_eq!(
        at(&look.steps),
        [(0, 0.2), (1, 0.4), (2, 0.6), (3, 0.8), (4, 1.0)],
        "from 0.2: a desk look fades in from dark too"
    );
    assert_eq!(at(&evenly(&names[..1])), [(0, 0.2)], "one step sits at 0.2");
    let span = look.span(0.4, Focus::All).unwrap_or_default();
    assert_eq!((span.0, span.1), (0, 2), "Groove empty: between Chill and Lift");
    assert!((span.2 - 0.5).abs() < 1e-6, "halfway");
    assert_eq!(look.span(0.9, Focus::All), Some((2, 2, 0.0)), "past the last recorded: it");
    assert_eq!(look.span(0.5, Focus::Dark), None);
    assert_eq!(
        (look.cell(0, Focus::All), look.cell(1, Focus::All)),
        (Cell::Recorded, Cell::Tweened)
    );
    assert_eq!(PhoneLook::default().cell(0, Focus::All), Cell::Empty);
    assert_eq!(look.nearest(0.45).map(|s| s.name.as_str()), Some("Groove"));
    assert_eq!(look.label(0.45), "Groove", "from the first step on: the nearest's name");
    assert_eq!(look.label(0.1), "Chill 50%", "below it, the first step fading");
    let saved = PhoneLook {
        steps: vec![
            Step {
                id: 0,
                name: "Low".into(),
                at: 0.0,
            },
            Step {
                id: 1,
                name: "High".into(),
                at: 1.0,
            },
        ],
        ..PhoneLook::default()
    };
    assert_eq!(saved.label(0.1), "Low", "a saved look's first step at 0 keeps its place: no fade");
    // The fader is also the intensity: below the first step, it and how much.
    let hang = PhoneLook {
        steps: vec![
            Step {
                id: 0,
                name: "Glow".into(),
                at: 0.2,
            },
            Step {
                id: 1,
                name: "Slam".into(),
                at: 1.0,
            },
        ],
        ..PhoneLook::default()
    };
    assert_eq!(hang.label(0.09), "Glow 45%");
    assert_eq!(hang.label(0.0), "Glow 0%");
    assert_eq!((hang.label(0.2), hang.label(0.9)), ("Glow".to_owned(), "Slam".to_owned()));
    assert_eq!(crate::looks::intensity(&hang.steps, 0.1), 0.5);
    assert_eq!(PhoneLook::default().label(0.5), "");
    let three = PhoneLook {
        steps: evenly(&names[..3]),
        ..look.clone()
    };
    let four = three.step_added("Peak");
    assert_eq!(at(&four), [(0, 0.2), (1, 0.467), (2, 0.733), (3, 1.0)], "evenly again");
    assert_eq!(at(&three.step_removed(1)), [(0, 0.2), (2, 1.0)]);
    assert_eq!(three.step_renamed(1, "Pocket")[1].name, "Pocket");
    assert_eq!(three.step_moved(1, 0.9)[1].at, 0.9, "held under its neighbour");
    assert_eq!(three.step_moved(1, 2.0)[1].at, 1.0);
    let swapped = three.step_reordered(0, 1);
    assert_eq!(at(&swapped), [(1, 0.2), (0, 0.6), (2, 1.0)], "the places stay");
    assert_eq!(crate::looks::new_name(&[look]), "Look 1");
}

#[test]
fn back_goes_to_the_committed_state_before() {
    let mut busk = playing("Verse");
    busk.press(BuskPress::Change {
        change: Change::Energy(1.0),
        at: 0.0,
    });
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Chorus".into())),
        at: 0.0,
    });
    let back = busk.press(BuskPress::Change {
        change: Change::Back,
        at: 0.0,
    });
    assert_eq!(
        back,
        vec![Drive::Look {
            look: "Verse".into(),
            energy: 1.0,
            focus: 1.0,
            fade: 0.0
        }]
    );
    busk.press(BuskPress::Change {
        change: Change::Back,
        at: 0.0,
    });
    assert_eq!((busk.look.clone(), busk.energy), (Some("Verse".into()), 1.0 / 3.0));
    // Queued, BACK waits for GO like any state change.
    busk.go = GoMode::Queued;
    busk.press(BuskPress::Change {
        change: Change::Energy(0.0),
        at: 0.0,
    });
    busk.press(BuskPress::Go);
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Back,
            at: 0.0
        }),
        vec![]
    );
    assert_eq!(busk.pending.count(), 1);
    assert_eq!(busk.press(BuskPress::Go), vec![look_at(1.0 / 3.0, 1.0)]);
}

#[test]
fn a_crossfade_rides_on_every_look_change() {
    use crate::busk::Crossfade;
    let mut busk = playing("Verse");
    busk.press(BuskPress::Crossfade(Crossfade::Seconds(2.0)));
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Energy(0.5),
            at: 0.0
        }),
        vec![Drive::Look {
            look: "Verse".into(),
            energy: 0.5,
            focus: 1.0,
            fade: 2.0
        }]
    );
    busk.press(BuskPress::Crossfade(Crossfade::Beats(4.0)));
    assert!((busk.fade_seconds() - 2.0).abs() < 1e-6, "four beats at an untapped 120");
}

#[test]
fn blind_auditions_hits_on_the_view_and_the_next_live_hit_is_the_last_auditioned() {
    use crate::busk::View;
    let palette = vec![tagged("White", &["hit"]), tagged("Red", &["hit"]), tagged("Blinder", &["hit"])];
    let mut busk = playing("Verse");
    assert_eq!(busk.press(BuskPress::View(View::Blind)), vec![Drive::View(View::Blind)]);
    assert_eq!(
        busk.press(BuskPress::Audition { palette: palette.clone() }),
        vec![Drive::Audition(palette[0].item.clone())]
    );
    assert_eq!(
        busk.press(BuskPress::Audition { palette: palette.clone() }),
        vec![Drive::Audition(palette[1].item.clone())],
        "again: the next"
    );
    busk.press(BuskPress::View(View::Live));
    let live = busk.press(BuskPress::Hit {
        item: Some(palette[2].clone()),
        at: 0.0,
    });
    assert_eq!(
        live,
        vec![Drive::Hit {
            item: palette[1].item.clone(),
            down: true
        }],
        "the auditioned one"
    );
    busk.press(BuskPress::Hit { item: None, at: 0.0 });
    let then = busk.press(BuskPress::Hit {
        item: Some(palette[2].clone()),
        at: 5_000.0,
    });
    assert_eq!(
        then,
        vec![Drive::Hit {
            item: palette[2].item.clone(),
            down: true
        }],
        "then as picked"
    );
}

#[test]
fn masters_move_at_once_whatever_go_mode_says() {
    use crate::busk::{Master, Masters};
    let mut busk = playing("Verse");
    busk.go = GoMode::Queued;
    assert_eq!(
        busk.press(BuskPress::Master(Master::Intensity, 0.5)),
        vec![Drive::Masters(Masters {
            intensity: 0.5,
            ..Masters::default()
        })]
    );
    assert_eq!(
        busk.press(BuskPress::Master(Master::FxSpeed, 9.0)),
        vec![Drive::Masters(Masters {
            intensity: 0.5,
            fx_speed: 4.0,
            ..Masters::default()
        })],
        "held in range"
    );
}

#[test]
fn lead_points_are_a_state_change_and_aim_the_movers() {
    let mut busk = playing("Verse");
    let leads = vec!["Centre".to_owned(), "Stage left".to_owned()];
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::Leads(leads.clone()),
            at: 0.0
        }),
        vec![Drive::Leads(leads.clone())]
    );
    let mut desk = PhoneDesk::of(vec![
        (
            Some("Movers A".into()),
            column(1, Family::Position, &[("Centre", "", &[]), ("Stage left", "", &[])]),
        ),
        (
            Some("Movers B".into()),
            column(2, Family::Position, &[("Centre", "", &[]), ("Stage left", "", &[])]),
        ),
        (Some("Spots".into()), column(3, Family::Position, &[("Home", "", &[])])),
    ]);
    desk.library.clear();
    assert_eq!(
        desk.lead_aim(&leads),
        vec![
            DeskPress::Select { column: 1, entry: 100 },
            DeskPress::Select { column: 2, entry: 201 }
        ],
        "shared round the points; a group with neither left"
    );
    assert!(desk.lead_aim(&[]).is_empty());
}

#[test]
fn the_focus_fader_plays_the_front_layer_by_default() {
    let desk = PhoneDesk::of(vec![
        (Some("Front Left".into()), column(1, Family::Level, &[("Full", "", &[])])),
        (Some("Front Right".into()), column(2, Family::Level, &[("Full", "", &[])])),
        (Some("Back Wash".into()), column(3, Family::Level, &[("Full", "", &[])])),
    ]);
    assert_eq!(desk.front_and_back(), (vec![0, 1], vec![2]));
    let level = |presses: &[DeskPress], column: u32| {
        presses.iter().find_map(|p| match p {
            DeskPress::Param {
                column: c,
                param: DeskParam::Level,
                value,
            } if *c == column => Some(*value),
            _ => None,
        })
    };
    let all = desk.focus_layer(1.0, &[]);
    assert_eq!(
        (level(&all, 1), level(&all, 3)),
        (Some(1.0), None),
        "all: the front full, the back as the look has it"
    );
    let silhouette = desk.focus_layer(Focus::Silhouette.at(), &[]);
    assert_eq!((level(&silhouette, 1), level(&silhouette, 3)), (Some(0.0), Some(1.0)));
    let lead = desk.focus_layer(Focus::Lead.at(), &[1]);
    assert_eq!(
        (level(&lead, 1), level(&lead, 2)),
        (Some(0.3), Some(1.0)),
        "the lead's front full, the rest ambient"
    );
    let between = desk.focus_layer(0.375, &[]);
    assert!((level(&between, 1).unwrap() - 0.15).abs() < 1e-6, "Silhouette to Ambient, halfway");
    assert_eq!(Focus::nearest(0.6), Focus::Ambient);
}

fn column(id: u32, family: Family, entries: &[(&str, &str, &[&str])]) -> DeskColumn {
    DeskColumn {
        id,
        name: format!("{id}"),
        family,
        whose: Whose::Show,
        locked: false,
        active: false,
        level: 1.0,
        rate: 1.0,
        size: 1.0,
        phase: 0.0,
        entries: entries
            .iter()
            .enumerate()
            .map(|(n, (name, swatch, tags))| DeskEntry {
                id: 100 * id + n as u32,
                name: (*name).into(),
                swatch: if swatch.is_empty() { vec![] } else { vec![(*swatch).into()] },
                flash: family == Family::Hit,
                live: false,
                held: false,
                off: *name == "OFF",
                level: match *name {
                    "Full" => Some(1.0),
                    "Half" => Some(0.5),
                    _ => None,
                },
                effect: (family == Family::Fx).then(|| name.to_lowercase()),
                tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            })
            .collect(),
    }
}

/// Front Wash and Movers, each a level, colour, FX and hits.
fn rig() -> PhoneDesk {
    let colours: &[(&str, &str, &[&str])] = &[
        ("Red", "#ff0000", &[]),
        ("Amber", "#ff9900", &[]),
        ("Deep", "#1030ff", &[]),
        ("OFF", "", &[]),
    ];
    let mut desk = PhoneDesk::of(vec![
        (
            Some("Front Wash".into()),
            column(1, Family::Level, &[("Half", "", &[]), ("Full", "", &[]), ("OFF", "", &[])]),
        ),
        (Some("Front Wash".into()), column(2, Family::Colour, colours)),
        (
            Some("Front Wash".into()),
            column(3, Family::Fx, &[("Breathe", "", &[]), ("Strobe", "", &["fill"])]),
        ),
        (
            Some("Front Wash".into()),
            column(
                4,
                Family::Hit,
                &[("White flash", "", &["hit"]), ("Blinder", "", &["hit", "final", "big"])],
            ),
        ),
        (Some("Movers".into()), column(5, Family::Level, &[("Full", "", &[])])),
        (Some("Movers".into()), column(6, Family::Colour, colours)),
        (Some("Movers".into()), column(7, Family::Hit, &[("White flash", "", &["hit"])])),
    ]);
    desk.library = vec![
        ("rise".into(), vec!["build".into()]),
        ("strobe".into(), vec!["fill".into(), "strobe".into()]),
    ];
    desk
}

#[test]
fn walk_in_is_made_from_the_desks_warm_colour_a_low_level_and_a_breathing_effect() {
    let desk = rig();
    assert_eq!(desk.wash_groups(), vec![0], "the wash, not the movers");
    // Each at once, whatever its column's last look came in over.
    let cut = |column: u32| DeskPress::Param {
        column,
        param: DeskParam::Fade,
        value: 0.0,
    };
    let walk_in = desk.hold_presses(Hold::WalkIn, 0.0);
    assert_eq!(
        walk_in,
        vec![
            cut(2),
            cut(1),
            cut(3),
            DeskPress::Select { column: 2, entry: 201 },
            DeskPress::Select { column: 1, entry: 100 },
            DeskPress::Param {
                column: 1,
                param: DeskParam::Level,
                value: 0.7
            },
            DeskPress::Select { column: 3, entry: 300 },
            DeskPress::Param {
                column: 5,
                param: DeskParam::Level,
                value: 0.0
            },
        ],
        "amber, Half brought to 35%, Breathe, the movers out; laid over what plays, nothing given back"
    );
    assert_eq!(desk.hold_columns(Hold::WalkIn), vec![1, 2, 3, 5], "what letting go gives back");
    let blue = desk.hold_presses(Hold::BlueOut, 0.0);
    assert!(
        blue.contains(&DeskPress::Select { column: 2, entry: 202 }),
        "the blue by its swatch"
    );
    let black = desk.hold_presses(Hold::BlackOut, 0.0);
    assert_eq!(
        black,
        vec![
            cut(1),
            DeskPress::Select { column: 1, entry: 102 },
            DeskPress::Param {
                column: 5,
                param: DeskParam::Level,
                value: 0.0
            }
        ],
        "OFF, or the master down"
    );
    let faded = desk.hold_presses(Hold::WalkIn, 2.0);
    assert!(
        faded.contains(&DeskPress::Param {
            column: 2,
            param: DeskParam::Fade,
            value: 2.0
        }) && !faded.contains(&DeskPress::ReleaseAll),
        "never a release of everything"
    );
}

#[test]
fn the_live_palettes_select_by_tags_with_a_looks_changes() {
    let mut desk = rig();
    fn names(desk: &PhoneDesk, kind: FxKind, look: Option<&str>) -> Vec<String> {
        desk.choices(kind, look).into_iter().map(|t| t.item.name().to_owned()).collect()
    }
    assert_eq!(
        names(&desk, FxKind::Hit, None),
        ["White flash", "Blinder"],
        "an entry once, its tags joined across groups"
    );
    assert_eq!(names(&desk, FxKind::Final, None), ["Blinder"]);
    assert_eq!(
        names(&desk, FxKind::Fill, None),
        ["Strobe"],
        "the desk's entry running the library's strobe, not the effect twice"
    );
    assert_eq!(
        names(&desk, FxKind::Build, None),
        ["rise"],
        "a library effect the desk doesn't have"
    );
    desk.looks = vec![crate::looks::PhoneLook {
        id: 1,
        name: "Verse".into(),
        steps: vec![],
        recorded: vec![],
        fx: vec![(FxKind::Hit, vec!["final".into()], vec!["big".into()])],
    }];
    assert_eq!(
        names(&desk, FxKind::Hit, Some("Verse")),
        ["White flash"],
        "the look leaves the big ones out"
    );
    let toggled = desk.looks[0].toggle(FxKind::Hit, "big", true);
    assert_eq!(
        toggled,
        crate::looks::LookPress::Fx {
            look: 1,
            kind: FxKind::Hit,
            include: vec!["final".into()],
            exclude: vec![]
        }
    );
    desk.live_fx = vec![(FxKind::Hit, vec!["final".into()])];
    assert_eq!(names(&desk, FxKind::Hit, None), ["Blinder"], "the desk's own tags");
}

#[test]
fn an_item_flashes_selects_or_adds_and_a_build_sets_its_strength() {
    let desk = rig();
    let white = FxItem::Entry("White flash".into());
    assert_eq!(
        desk.item_presses(&white, true),
        vec![
            FxRun::Press(DeskPress::Flash {
                column: 4,
                entry: 400,
                down: true
            }),
            FxRun::Press(DeskPress::Flash {
                column: 7,
                entry: 700,
                down: true
            })
        ]
    );
    let strobe = FxItem::Entry("Strobe".into());
    // A latching entry flashed too: over the show, the column not taken.
    assert_eq!(
        desk.item_presses(&strobe, true),
        vec![FxRun::Press(DeskPress::Flash {
            column: 3,
            entry: 301,
            down: true
        })]
    );
    assert_eq!(
        desk.item_presses(&strobe, false),
        vec![FxRun::Press(DeskPress::Flash {
            column: 3,
            entry: 301,
            down: false
        })]
    );
    let rise = FxItem::Effect("rise".into());
    assert_eq!(
        desk.item_presses(&rise, true),
        vec![FxRun::AddFlashed {
            column: 3,
            effect: "rise".into()
        }],
        "added where there's none, flashed"
    );
    assert_eq!(
        desk.strength_presses(&strobe, 0.4),
        vec![
            DeskPress::Param {
                column: 3,
                param: DeskParam::Level,
                value: 0.4
            },
            DeskPress::Param {
                column: 3,
                param: DeskParam::Size,
                value: 0.4
            }
        ]
    );
    assert_eq!(
        desk.library_run(&[0, 1], "strobe"),
        vec![FxRun::Press(DeskPress::Select { column: 3, entry: 301 })],
        "Movers has no FX column"
    );
}

#[test]
fn half_time_scales_every_running_effect() {
    let mut desk = rig();
    desk.groups[0].columns[2].entries[0].live = true;
    desk.groups[0].columns[2].rate = 2.0;
    assert_eq!(desk.running().len(), 1);
    assert_eq!(
        desk.speed_presses(0.5),
        vec![DeskPress::Param {
            column: 3,
            param: DeskParam::Rate,
            value: 1.0
        }]
    );
    // An effect started and let go of under the pad leaves the column at the
    // pad's time: it's given its own back with the pad.
    desk.groups[0].columns[2].entries[0].live = false;
    desk.groups[0].columns[2].rate = 0.5;
    assert_eq!(
        desk.speed_presses(2.0),
        vec![DeskPress::Param {
            column: 3,
            param: DeskParam::Rate,
            value: 1.0
        }]
    );
    assert!(desk.running_speed_presses(2.0).is_empty());
    let mut busk = Busk::default();
    assert_eq!(busk.press(BuskPress::Time(TimeScale::Double)), vec![Drive::Speed(2.0)]);
    assert_eq!(
        busk.press(BuskPress::Time(TimeScale::Half)),
        vec![Drive::Speed(0.25)],
        "double to half"
    );
    assert_eq!(
        busk.press(BuskPress::Time(TimeScale::Half)),
        vec![Drive::Speed(2.0)],
        "pressed again: normal"
    );
}

#[test]
fn colour_presets_are_made_from_the_colours_by_hue() {
    use crate::desk::presets_from;
    let colours: Vec<(String, String)> = [
        ("Red", "#ff0000"),
        ("Blue", "#0000ff"),
        ("Amber", "#ff9900"),
        ("White", "#ffffff"),
        ("Teal", "#00c0a0"),
    ]
    .iter()
    .map(|(n, c)| ((*n).into(), (*c).into()))
    .collect();
    let presets = presets_from(&colours);
    let shown: Vec<(String, Vec<String>)> = presets
        .iter()
        .map(|t| (t.name.clone(), t.colours.iter().map(|(n, _)| n.clone()).collect()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Warm".into(), vec!["Red".into(), "Amber".into()]),
            ("Cool".into(), vec!["Teal".into(), "Blue".into()]),
            (
                "Song".into(),
                vec!["Red".into(), "Blue".into(), "Amber".into(), "White".into(), "Teal".into()]
            ),
            ("Mono".into(), vec!["White".into()]),
        ]
    );
    let mut busk = Busk::default();
    busk.colour_on_hit = true;
    assert_eq!(
        busk.press(BuskPress::Change {
            change: Change::NextColour,
            at: 0.0
        }),
        vec![],
        "waits for the hit"
    );
    let on_hit = busk.press(BuskPress::Hit {
        item: Some(tagged("White", &["hit"])),
        at: 0.0,
    });
    assert_eq!(on_hit.last(), Some(&Drive::Colour { preset: 0, colour: 1 }));
}

mod auto {
    use crate::auto::{Act, Auto, BARS_A_LOOK, Heard};
    use crate::live_fx::{FxItem, Tagged};

    fn looks() -> Vec<String> {
        ["Verse", "Chorus", "Bridge", "Outro"].iter().map(|n| (*n).to_owned()).collect()
    }

    fn tag(name: &str) -> Tagged {
        Tagged {
            item: FxItem::Entry(name.into()),
            tags: vec![],
        }
    }

    fn heard<'a>(
        now: f64,
        section: Option<i64>,
        looks: &'a [String],
        hits: &'a [Tagged],
        builds: &'a [Tagged],
        fills: &'a [Tagged],
    ) -> Heard<'a> {
        Heard {
            now,
            beat: Some(0.0),
            bpm: 120.0,
            beats_a_bar: 4.0,
            section,
            look: Some("Verse"),
            energy: 0.3,
            looks,
            hits,
            builds,
            fills,
        }
    }

    #[test]
    fn it_queues_a_fresh_look_at_another_energy() {
        let auto = Auto::default();
        let (look, energy) = auto.pick_next(&looks(), Some("Verse"), 0.3, 0.0).unwrap();
        assert!(look != "Verse" && energy > 0.3, "{look} {energy}: up from calm");
        let (_, down) = auto.pick_next(&looks(), Some("Verse"), 0.9, 0.5).unwrap();
        assert!(down < 0.9, "down from wild");
        assert!(Auto::default().pick_next(&[], None, 0.5, 0.5).is_none());
    }

    #[test]
    fn it_fires_on_a_section_change_and_queues_the_next() {
        let (looks, none) = (looks(), Vec::new());
        let mut auto = Auto::default();
        let first = auto.tick(&heard(0.0, Some(1), &looks, &none, &none, &none), 0.4);
        let Some(Act::Queue { look: queued, .. }) = first.first().cloned() else {
            panic!("{first:?}")
        };
        assert!(
            auto.tick(&heard(100.0, Some(1), &looks, &none, &none, &none), 0.4).is_empty(),
            "the same section: it waits"
        );
        let moved = auto.tick(&heard(200.0, Some(2), &looks, &none, &none, &none), 0.4);
        assert!(matches!(&moved[0], Act::Fire { look, .. } if *look == queued), "{moved:?}");
        assert!(
            matches!(moved.last(), Some(Act::Queue { look, .. }) if *look != queued),
            "the next queued, not the same again"
        );
    }

    #[test]
    fn with_no_sections_it_moves_on_every_few_bars_with_a_fill_before() {
        let (looks, none) = (looks(), Vec::new());
        let fills = vec![tag("Strobe")];
        let bar = 2_000.0;
        let mut auto = Auto::default();
        auto.tick(&heard(0.0, None, &looks, &none, &none, &fills), 0.4);
        let last_beat = f64::from(BARS_A_LOOK - 1) * bar + 3.0 * 500.0;
        let fill = auto.tick(&heard(last_beat, None, &looks, &none, &none, &fills), 0.4);
        assert!(
            fill.contains(&Act::Fill {
                item: FxItem::Entry("Strobe".into()),
                down: true
            }),
            "{fill:?}"
        );
        let fired = auto.tick(&heard(f64::from(BARS_A_LOOK) * bar, None, &looks, &none, &none, &fills), 0.4);
        assert_eq!(
            fired[0],
            Act::Fill {
                item: FxItem::Entry("Strobe".into()),
                down: false
            },
            "the fill let go as it fires"
        );
        assert!(matches!(fired[1], Act::Fire { .. }));
    }

    #[test]
    fn a_person_wins_and_go_and_reroll_work_on_the_queue() {
        let (looks, hits, none) = (looks(), vec![tag("White")], Vec::new());
        let mut auto = Auto::default();
        auto.tick(&heard(0.0, None, &looks, &hits, &none, &none), 0.0);
        auto.manual(0.0, 120.0);
        // An odd bar with a low roll would hit; held off for two bars.
        assert!(auto.tick(&heard(2_100.0, None, &looks, &hits, &none, &none), 0.0).is_empty());
        let hit = auto.tick(&heard(6_100.0, None, &looks, &hits, &none, &none), 0.0);
        assert_eq!(hit, vec![Act::Hit(tag("White"))], "after the hold-off");
        let queued = auto.next.clone().unwrap().0;
        let rerolled = auto.reroll(&looks, Some("Verse"), 0.3, 0.0);
        assert!(matches!(&rerolled[0], Act::Queue { look, .. } if *look != queued));
        let go = auto.fire(&heard(7_000.0, None, &looks, &hits, &none, &none), 0.2);
        assert!(
            matches!(go[0], Act::Fire { .. }) && auto.next.is_some(),
            "GO fires it, the next queued"
        );
    }
}

#[test]
fn song_cues_travel_to_the_desk_and_back_to_song_lets_go_of_everything() {
    use crate::busk::{Busk, BuskPress, Change, Drive, Hold, SongCues};
    let mut busk = Busk::default();
    busk.auto = true;
    assert_eq!(busk.cues, SongCues::All, "the song's lighting plays by default");
    assert_eq!(
        busk.press(BuskPress::SongCues(SongCues::Hits)),
        vec![Drive::SongCues(SongCues::Hits)]
    );
    assert_eq!(busk.cues, SongCues::Hits);
    busk.press(BuskPress::Hold(Hold::WalkIn));
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Warm".into())),
        at: 0.0,
    });
    busk.press(BuskPress::Talking);
    assert!(busk.auto && busk.talking && busk.look.is_some());
    let drives = busk.press(BuskPress::BackToSong);
    assert_eq!(drives, vec![Drive::Talking(false), Drive::Release, Drive::SongCues(SongCues::All)]);
    assert!(!busk.auto && !busk.talking, "AUTO off, or it would take the stage again");
    assert_eq!((busk.look.clone(), busk.hold, busk.cues), (None, None, SongCues::All));
    // It travels: an older controller's busk (no cues) reads as All.
    let mut old = serde_json::to_value(&busk).expect("a value");
    old.as_object_mut().expect("an object").remove("cues");
    let read: Busk = serde_json::from_value(old).expect("still a busk");
    assert_eq!(read.cues, SongCues::All);
}

/// A library look taken up plays by its name at the focus it opens on; the
/// overlay is the Talking switch; a look held back runs on the clock.
#[test]
fn a_library_look_is_taken_up_as_a_press_would() {
    use crate::busk::{Busk, Drive};
    let mut busk = Busk::default();
    let drives = busk.take_library_look("tide", 0.0);
    assert_eq!(busk.look.as_deref(), Some("Tide"));
    assert!(
        drives.iter().any(|d| matches!(d, Drive::Look { look, .. } if look == "Tide")),
        "{drives:?}"
    );
    let library = ignition_library::Library::shared();
    let overlay = library
        .looks
        .iter()
        .find(|(_, look)| look.kind == "overlay")
        .map(|(id, _)| id.clone());
    let _ = busk.take_library_look(&overlay.expect("an overlay"), 0.0);
    assert!(busk.talking && busk.look.as_deref() == Some("Tide"));
    assert!(!busk.ticking());
    busk.auto = true;
    assert!(busk.ticking());
}

/// An ending tapped, and before the walk-in is up the next song's look, a hold
/// or Play: none of the rest of the ending comes over it, and the black out it
/// laid is let go.
#[test]
fn an_ending_is_over_once_something_else_is_up() {
    let ended = || {
        let mut busk = playing("Verse");
        busk.press(BuskPress::EndingDown {
            swell: None,
            final_hit: None,
            at: 0.0,
        });
        busk.press(BuskPress::EndingUp {
            final_hit: None,
            at: 100.0,
        });
        busk
    };
    let next = |at: f64| BuskPress::Change {
        change: Change::Look(Some("Chorus".into())),
        at,
    };
    // Before the dark, and in it.
    for (at, dark) in [(500.0, false), (1_500.0, true)] {
        let mut busk = ended();
        busk.tick(at);
        assert_eq!(busk.hold, dark.then_some(Hold::BlackOut));
        let drives = busk.press(next(at));
        assert_eq!(drives.contains(&Drive::HoldOff { hold: Hold::BlackOut }), dark, "{drives:?}");
        assert_eq!((busk.tick(60_000.0), busk.hold), (vec![], None));

        let mut busk = ended();
        busk.tick(at);
        let drives = busk.transport_started();
        assert_eq!(drives.contains(&Drive::HoldOff { hold: Hold::BlackOut }), dark, "{drives:?}");
        let look = |drive: &Drive| matches!(drive, Drive::Look { look, .. } if look == "Verse");
        assert_eq!(drives.iter().any(look), dark, "the look is back up: {drives:?}");
        assert_eq!((busk.tick(60_000.0), busk.hold), (vec![], None));

        let mut busk = ended();
        busk.tick(at);
        busk.press(BuskPress::Hold(Hold::BlackOut));
        let held = busk.hold;
        assert_eq!((busk.tick(60_000.0), busk.hold), (vec![], held));
        assert_eq!(held, (!dark).then_some(Hold::BlackOut), "pressed off, or on for good");
    }
}

/// STOP on a fast song: the stage frozen after the effect has let go, not the
/// one it cut.
#[test]
fn a_stop_on_a_fast_song_freezes_after_its_effect() {
    let mut busk = playing("Verse");
    busk.bpm = 180.0;
    busk.press(BuskPress::Stop {
        item: Some(tagged("Halt", &["stop"])),
        at: 0.0,
    });
    assert_eq!(busk.tick(crate::busk::HIT_PLAYS_FOR_MS - 1.0), vec![]);
    assert_eq!(busk.tick(crate::busk::HIT_PLAYS_FOR_MS).len(), 1, "the effect let go");
    assert_eq!(busk.tick(2_000.0), vec![Drive::Freeze(Some(STOP_LOW))]);
}

/// The ending tapped, then the mind changed: no black out and no walk-in come
/// after, and nothing held stays on.
#[test]
fn back_to_the_song_calls_off_the_ending_and_lets_go_of_what_is_held() {
    for press in [BuskPress::BackToSong, BuskPress::LetGo] {
        let mut busk = playing("Verse");
        let last = tagged("Big white", &["final"]);
        busk.press(BuskPress::EndingDown {
            swell: Some(FxItem::Entry("Swell".into())),
            final_hit: None,
            at: 0.0,
        });
        busk.press(BuskPress::EndingUp {
            final_hit: Some(last.clone()),
            at: 100.0,
        });
        busk.press(BuskPress::Groove { down: true, at: 200.0 });
        let held = tagged("Blinder", &["hit"]);
        busk.press(BuskPress::Hit {
            item: Some(held.clone()),
            at: 300.0,
        });
        let drives = busk.press(press);
        assert!(drives.contains(&Drive::Freeze(None)));
        for item in [last.item, held.item] {
            assert!(drives.contains(&Drive::Hit { item, down: false }), "{drives:?}");
        }
        assert_eq!(busk.tick(60_000.0), vec![], "nothing left to come");
        assert!(!busk.ending_on() && !busk.freezing());
    }
}

/// AUTO over what a person does: an ending on its way ends the stage, a
/// queued look stays queued, the build's length stays theirs, and its own
/// hit is held long enough to be seen.
#[test]
fn auto_leaves_a_persons_ending_queue_and_length() {
    use crate::auto::{Act, BARS_A_LOOK};
    use crate::live_play::AutoAsk;
    let desk = PhoneDesk {
        looks: ["Verse", "Chorus", "Bridge"]
            .iter()
            .map(|name| crate::looks::PhoneLook {
                name: (*name).into(),
                ..crate::looks::PhoneLook::default()
            })
            .collect(),
        ..PhoneDesk::default()
    };
    let bar = 2_000.0;
    let mark = f64::from(BARS_A_LOOK) * bar;
    let playing = || {
        let mut busk = Busk::default();
        busk.auto = true;
        busk.beat = Some(0.0);
        busk.auto_play(&desk, AutoAsk::Think, 0.0, None);
        busk
    };

    let mut busk = playing();
    busk.press(BuskPress::EndingDown {
        swell: None,
        final_hit: None,
        at: mark - 500.0,
    });
    busk.press(BuskPress::EndingUp {
        final_hit: None,
        at: mark - 450.0,
    });
    assert!(busk.ending_due());
    let acts = busk.auto_play(&desk, AutoAsk::Think, mark + 10.0, None);
    assert!(acts.is_empty() && busk.ending_due(), "{acts:?}");
    let mut drives = Vec::new();
    for ms in 0..200 {
        drives.extend(busk.tick(mark + f64::from(ms) * 40.0));
    }
    let dark = |drive: &Drive| matches!(drive, Drive::Hold { hold: Hold::BlackOut, .. });
    assert!(drives.iter().any(dark), "{drives:?}");

    let mut busk = playing();
    let strobe = FxItem::Entry("Strobe".into());
    busk.build_length = Some(8.0);
    busk.go = GoMode::Queued;
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Chorus".into())),
        at: 100.0,
    });
    busk.fill = Some(strobe.clone());
    let tagged = Tagged {
        item: strobe.clone(),
        tags: Vec::new(),
    };
    let drives = busk.act(
        vec![
            Act::Fill {
                item: strobe.clone(),
                down: false,
            },
            Act::Build {
                item: strobe.clone(),
                bars: 1.0,
            },
            Act::Hit(tagged),
        ],
        200.0,
    );
    assert_eq!(busk.pending.look, Some(Some("Chorus".into())));
    assert_eq!(busk.build_length, Some(8.0));
    assert_eq!(busk.build.as_ref().and_then(|build| build.length), Some(1.0));
    let up = Drive::Hit { item: strobe, down: false };
    assert!(!drives.contains(&up) && !busk.tick(300.0).contains(&up), "held yet");
    assert!(busk.tick(500.0).contains(&up));
    busk.tick(2_300.0);
    assert!(busk.build.is_none(), "over");
    assert_eq!(busk.pending.look, Some(Some("Chorus".into())), "queued still");

    // A stop over AUTO's last beat: its fill goes.
    let desk = PhoneDesk {
        library: vec![("strobe fill".into(), vec!["fill".into()])],
        ..desk.clone()
    };
    let mut busk = playing();
    let fill = busk.auto_play(&desk, AutoAsk::Think, mark - 400.0, None);
    assert!(fill.iter().any(|drive| matches!(drive, Drive::Fill { down: true, .. })), "{fill:?}");
    busk.press(BuskPress::Groove {
        down: true,
        at: mark - 300.0,
    });
    let gone = busk.auto_play(&desk, AutoAsk::Think, mark - 200.0, None);
    assert!(matches!(gone.as_slice(), [Drive::Fill { down: false, .. }]), "{gone:?}");
}

/// Tapped again, AUTO is as far into its look as it was; another tempo
/// goes on from there.
#[test]
fn auto_counts_on_through_a_tap() {
    use crate::auto::{Act, Auto, BARS_A_LOOK, Heard};
    let looks = vec!["Verse".to_owned(), "Chorus".to_owned()];
    let heard = |now: f64, beat: f64, bpm: f64| Heard {
        now,
        beat: Some(beat),
        bpm,
        beats_a_bar: 4.0,
        section: None,
        look: Some("Verse"),
        energy: 0.3,
        looks: &looks,
        hits: &[],
        builds: &[],
        fills: &[],
    };
    let fires = |acts: &[Act]| acts.iter().any(|act| matches!(act, Act::Fire { .. }));
    let mut auto = Auto::default();
    // Five bars in at 120, tapped at 60: the rest at four seconds a bar.
    for bar in 0..=5 {
        assert!(!fires(&auto.tick(&heard(f64::from(bar) * 2_000.0, 0.0, 120.0), 0.9)));
    }
    let left = BARS_A_LOOK as i32 - 5;
    for bar in 0..left {
        assert!(
            !fires(&auto.tick(&heard(10_010.0 + f64::from(bar) * 4_000.0, 10_000.0, 60.0), 0.9)),
            "{bar}"
        );
    }
    assert!(fires(&auto.tick(&heard(10_010.0 + f64::from(left) * 4_000.0, 10_000.0, 60.0), 0.9)));
}

/// A build half way goes on from half way at a tempo changed under it.
#[test]
fn a_build_goes_on_from_where_it_is_at_another_tempo() {
    let mut busk = Busk::default();
    busk.build_length = Some(8.0);
    busk.press(BuskPress::Build {
        item: FxItem::Effect("riser".into()),
        at: 0.0,
    });
    busk.tick(8_000.0);
    let strength = |busk: &Busk| busk.build.as_ref().map_or(0.0, |build| build.strength);
    assert!((strength(&busk) - 0.5).abs() < 0.01);
    busk.press(BuskPress::Double);
    busk.tick(8_040.0);
    assert!((strength(&busk) - 0.5).abs() < 0.02, "{}", strength(&busk));
    busk.tick(10_040.0);
    assert!((strength(&busk) - 0.75).abs() < 0.02, "{}", strength(&busk));
}

/// A black out pressed while the stage is frozen: the freeze goes, or the
/// stage would stay as it was held, and nothing freezes it again.
#[test]
fn a_black_out_shows_through_a_held_stop() {
    let mut busk = playing("Verse");
    busk.press(BuskPress::Groove { down: true, at: 0.0 });
    let drives = busk.press(BuskPress::Hold(Hold::BlackOut));
    let at = |wanted: &dyn Fn(&Drive) -> bool| drives.iter().position(wanted);
    let thawed = at(&|drive| *drive == Drive::Freeze(None)).expect("let go");
    assert!(thawed < at(&|drive| matches!(drive, Drive::Hold { .. })).unwrap());
    assert!(!busk.tick(500.0).iter().any(|drive| matches!(drive, Drive::Freeze(_))));
}

/// A look waiting for the downbeat doesn't take off a black out pressed
/// meanwhile, and lands when it's asked for.
#[test]
fn a_look_on_its_way_leaves_a_black_out_on() {
    let mut busk = playing("Verse");
    for tap in 0..4 {
        busk.press(BuskPress::Tap(f64::from(tap) * 500.0));
    }
    busk.go = GoMode::NextBeat;
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Chorus".into())),
        at: 1_600.0,
    });
    busk.press(BuskPress::Hold(Hold::BlackOut));
    for at in [2_000.0, 4_000.0, 8_000.0] {
        assert!(!busk.tick(at).iter().any(|drive| matches!(drive, Drive::HoldOff { .. })));
    }
    assert_eq!(busk.hold, Some(Hold::BlackOut));
    assert_eq!(busk.look.as_deref(), Some("Verse"));
}

/// What's queued waits under a black out: a fill let go doesn't land it.
#[test]
fn a_fill_let_go_leaves_a_black_out_on() {
    let mut busk = playing("Verse");
    busk.press(BuskPress::SetGoMode(GoMode::Queued));
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Chorus".into())),
        at: 0.0,
    });
    busk.press(BuskPress::Fill(Some(tagged("Roll", &["fill"]).item)));
    busk.press(BuskPress::Hold(Hold::BlackOut));
    let drives = busk.press(BuskPress::Fill(None));
    assert_eq!(busk.hold, Some(Hold::BlackOut));
    assert!(
        !drives
            .iter()
            .any(|drive| matches!(drive, Drive::HoldOff { .. } | Drive::Look { .. })),
        "{drives:?}"
    );
}
