use chart::{PageBar, PageSection, Slot};

use super::*;
use tool::{Anchor, Rect, Value};

fn bar(number: u32, slots: Vec<Slot>) -> PageBar {
    PageBar {
        number,
        meter: (4, 4),
        slots,
        ..PageBar::default()
    }
}

fn slot(at: u32, symbol: &str, pushed: Option<Push>) -> Slot {
    Slot {
        at,
        length: BEAT,
        kind: SlotKind::Chord {
            symbol: symbol.into(),
            pushed,
        },
    }
}

/// Three bars of 4/4: G; C on 1 and D pushed on 3; Em.
fn page() -> ChartPage {
    ChartPage {
        title: "Song".into(),
        meter: (4, 4),
        sections: vec![
            PageSection {
                name: "Verse".into(),
                bars: vec![
                    bar(1, vec![slot(0, "G", None)]),
                    bar(2, vec![slot(0, "C", None), slot(2 * BEAT, "D", Some(Push::Eighth))]),
                ],
            },
            PageSection {
                name: "Chorus".into(),
                bars: vec![PageBar {
                    lyric: Some("Raise it".into()),
                    ..bar(3, vec![slot(0, "Em", None)])
                }],
            },
        ],
        ..ChartPage::default()
    }
}

fn anchor(id: &str, kind: &str, fields: &[(&str, f64)]) -> Anchor {
    Anchor {
        id: id.into(),
        kind: kind.into(),
        rect: Rect::default(),
        parent: None,
        fields: fields.iter().map(|(n, v)| ((*n).into(), Value::Num(*v))).collect(),
    }
}

fn geometry() -> Geometry {
    Geometry {
        anchors: vec![
            anchor("page:1", "page", &[("number", 1.0)]),
            anchor("bar:2", "bar", &[("number", 2.0)]),
            anchor("bar:3", "bar", &[("number", 3.0)]),
            anchor("beat:2.960", "beat", &[("bar", 2.0), ("tick", 960.0), ("beat", 3.0)]),
            anchor("chord:2.960", "chord", &[("bar", 2.0), ("tick", 960.0), ("beat", 3.0)]),
            anchor("cue:1", "cue", &[("bar", 3.0)]),
            anchor("section:1", "section", &[("section", 1.0), ("bar", 1.0)]),
            anchor("section:2", "section", &[("section", 2.0), ("bar", 3.0)]),
        ],
        ..Geometry::default()
    }
}

fn over(text: &str) -> Option<Typing> {
    Some(Typing {
        entry: Entry::Chord,
        text: text.to_owned(),
        selected: true,
    })
}

fn chord(text: &str) -> Option<Typing> {
    Some(Typing {
        entry: Entry::Chord,
        text: text.into(),
        selected: false,
    })
}

fn beat(bar: u32, beat: u32) -> Editing {
    Editing {
        selected: Selected::Beat { bar, beat },
        typing: None,
    }
}

fn plain() -> Held {
    Held::default()
}

/// A quarter.
const BEAT: u32 = chart::TICKS_PER_WHOLE / 4;
const SHIFT: Held = Held {
    shift: true,
    ctrl: false,
    alt: false,
};
const CTRL: Held = Held {
    shift: false,
    ctrl: true,
    alt: false,
};

#[test]
fn a_press_on_a_chord_or_a_beat_selects_that_beat() {
    let geometry = geometry();
    assert_eq!(
        press(&geometry, &Editing::default(), &["chord:2.960", "beat:2.960", "bar:2"], plain()).selected,
        Selected::Beat { bar: 2, beat: 3 }
    );
    assert_eq!(
        press(&geometry, &Editing::default(), &["beat:2.960", "bar:2"], plain()).selected,
        Selected::Beat { bar: 2, beat: 3 }
    );
}

#[test]
fn a_press_on_a_bar_or_a_mark_in_it_selects_the_bar_and_the_page_nothing() {
    let geometry = geometry();
    assert_eq!(
        press(&geometry, &beat(2, 1), &["bar:3", "page:1"], plain()).selected,
        Selected::Bar(3)
    );
    assert_eq!(
        press(&geometry, &Editing::default(), &["cue:1", "page:1"], plain()).selected,
        Selected::Bar(3)
    );
    assert_eq!(press(&geometry, &beat(2, 1), &["page:1"], plain()).selected, Selected::Nothing);
    assert_eq!(press(&geometry, &beat(2, 1), &[], plain()).selected, Selected::Nothing);
}

#[test]
fn a_shift_press_selects_the_bars_between() {
    let geometry = geometry();
    assert_eq!(
        press(
            &geometry,
            &Editing {
                selected: Selected::Bar(3),
                typing: None
            },
            &["bar:2"],
            SHIFT
        )
        .selected,
        Selected::Bars { from: 2, to: 3 }
    );
}

#[test]
fn a_press_drops_a_chord_half_typed() {
    let typing = Editing {
        selected: Selected::Beat { bar: 2, beat: 1 },
        typing: chord("Am"),
    };
    assert_eq!(press(&geometry(), &typing, &["bar:3"], plain()).typing, None);
}

#[test]
fn arrows_move_by_beat_across_barlines_and_stop_at_the_ends() {
    let page = page();
    assert_eq!(
        key(&page, &beat(1, 4), "ArrowRight", plain()).editing.selected,
        Selected::Beat { bar: 2, beat: 1 }
    );
    assert_eq!(
        key(&page, &beat(2, 1), "ArrowLeft", plain()).editing.selected,
        Selected::Beat { bar: 1, beat: 4 }
    );
    assert_eq!(
        key(&page, &beat(3, 4), "ArrowRight", plain()).editing.selected,
        Selected::Beat { bar: 3, beat: 4 }
    );
    assert_eq!(
        key(&page, &beat(1, 1), "ArrowLeft", plain()).editing.selected,
        Selected::Beat { bar: 1, beat: 1 }
    );
    assert_eq!(
        key(
            &page,
            &Editing {
                selected: Selected::Bar(2),
                typing: None
            },
            "ArrowRight",
            plain()
        )
        .editing
        .selected,
        Selected::Bar(3)
    );
}

#[test]
fn ctrl_arrows_move_by_bar() {
    let page = page();
    assert_eq!(
        key(&page, &beat(1, 3), "ArrowRight", CTRL).editing.selected,
        Selected::Beat { bar: 2, beat: 1 }
    );
}

#[test]
fn a_chord_is_typed_on_a_beat_and_put_with_enter() {
    let page = page();
    let started = key(&page, &beat(2, 3), "k", CTRL);
    let there = started.editing.typing.as_ref().map(|t| (t.text.as_str(), t.selected));
    assert_eq!(there, Some(("D", true)), "the chord there, to type over");
    let left = key(&page, &started.editing, "Enter", plain());
    assert_eq!(left.action, None, "left as it is");
    let typed = ["a", "m", "7"]
        .iter()
        .fold(started.editing, |editing, k| key(&page, &editing, k, plain()).editing);
    assert_eq!(typed.typing.as_ref().map(|t| t.text.as_str()), Some("am7"));
    let put = key(&page, &typed, "Enter", plain());
    assert_eq!(
        put.action,
        Some(ChartAction::SetChord {
            bar: 2,
            beat: 3,
            chord: "Am7".into()
        })
    );
    assert_eq!(put.editing, beat(2, 3));
}

/// Every bar taken out under a chord being typed (undone, or by someone else).
#[test]
fn keys_in_a_chart_of_no_bars_do_not_stop_it() {
    let none = ChartPage::default();
    let typed = key(&page(), &beat(1, 1), "f", plain()).editing;
    for name in ["Tab", " ", "Enter", "Escape", "ArrowRight", "a"] {
        key(&none, &typed, name, plain());
        key(&none, &beat(1, 1), name, plain());
    }
    let on = key(&none, &typed, "Tab", plain());
    assert_eq!(on.then, Some(ChartAction::AddBar { after: 1 }), "a bar to go on in");
}

#[test]
fn a_root_letter_on_a_beat_starts_typing_with_it() {
    let started = key(&page(), &beat(1, 1), "f", plain());
    assert_eq!(started.editing.typing.as_ref().map(|t| t.text.as_str()), Some("F"));
    assert_eq!(started.action, None);
}

#[test]
fn in_a_chart_in_numbers_b_begins_a_flat_degree() {
    let numbers = ChartPage {
        sections: vec![PageSection {
            name: "Verse".into(),
            bars: vec![bar(1, vec![slot(0, "1maj7", None)]), bar(2, vec![slot(0, "6m", None)])],
        }],
        ..page()
    };
    let typed = |page: &ChartPage| key(page, &beat(1, 1), "b", plain()).editing.typing.map(|t| t.text);
    assert_eq!((typed(&numbers), typed(&page())), (Some("b".to_owned()), Some("B".to_owned())));
}

#[test]
fn delete_lets_the_chord_before_carry_on_then_rests() {
    // Bar 2: C on 1, D pushed on 3.
    let deleted = |bar, beat| key(&page(), &self::beat(bar, beat), "Delete", plain()).action;
    assert_eq!(
        deleted(2, 3),
        Some(ChartAction::CarryOver { bar: 2, beat: 3 }),
        "D taken out: C carries on"
    );
    assert_eq!(
        deleted(2, 1),
        Some(ChartAction::SetRest { bar: 2, beat: 1 }),
        "a bar's first chord: a rest"
    );
    assert_eq!(
        deleted(2, 2),
        Some(ChartAction::SetRest { bar: 2, beat: 2 }),
        "no chord of its own: a rest"
    );
}

/// A section's name selected (just added, say): a letter is a chord on its
/// first beat, and the arrows go to the beats beside it.
#[test]
fn a_section_s_name_selected_a_letter_is_its_first_chord() {
    let page = page();
    let first = page.sections[1].bars[0].number;
    let named = Editing {
        selected: Selected::Section(2),
        typing: None,
    };
    let letter = key(&page, &named, "g", plain()).editing;
    let at = Selected::Beat { bar: first, beat: 1 };
    assert_eq!(
        letter,
        Editing {
            selected: at,
            typing: chord("G")
        }
    );
    assert_eq!(key(&page, &named, "ArrowRight", plain()).editing.selected, at);
    let before = key(&page, &named, "ArrowLeft", plain()).editing.selected;
    assert_eq!(before.bar(), Some(first - 1));
}

#[test]
fn a_chord_typed_in_small_letters_is_written_in_capitals() {
    for (typed, written) in [("ebm7/bb", "Ebm7/Bb"), ("'a", "'A"), ("Dadd9", "Dadd9"), ("bb", "Bb")] {
        assert_eq!(super::capitals(typed, false), written);
    }
    assert_eq!(super::capitals("b7", true), "b7", "a flat degree");
}

/// Tab on the last bar puts its chord and adds a bar to go on in; over a
/// chord left as it is, only the bar. A chord taken out there adds none.
#[test]
fn tab_past_the_last_bar_adds_one() {
    let page = page();
    let last = page.bars().last().expect("bars").number;
    let on = |typing| Editing {
        selected: Selected::Beat { bar: last, beat: 1 },
        typing,
    };
    let put = key(&page, &on(chord("F")), "Tab", plain());
    assert!(matches!(put.action, Some(ChartAction::SetChord { bar, .. }) if bar == last));
    assert_eq!(put.then, Some(ChartAction::AddBar { after: last }));
    let kept = key(&page, &on(over("Em")), "Tab", plain());
    assert_eq!((kept.action, kept.then), (Some(ChartAction::AddBar { after: last }), None));
    let taken_out = key(&page, &on(chord("")), "Tab", plain());
    assert_eq!(
        (taken_out.action, taken_out.then),
        (Some(ChartAction::SetRest { bar: last, beat: 1 }), None)
    );
    for out in [put.editing, kept.editing] {
        assert_eq!(out.selected, Selected::Beat { bar: last + 1, beat: 1 });
        assert_eq!(out.typing, chord(""), "what's typed next isn't over the chord just put");
    }
}

#[test]
fn space_puts_and_goes_to_the_next_beat_and_tab_to_the_next_bar() {
    let page = page();
    let typing = Editing {
        selected: Selected::Beat { bar: 1, beat: 4 },
        typing: chord("D7"),
    };
    let spaced = key(&page, &typing, " ", plain());
    assert_eq!(
        spaced.action,
        Some(ChartAction::SetChord {
            bar: 1,
            beat: 4,
            chord: "D7".into()
        })
    );
    assert_eq!(
        spaced.editing,
        Editing {
            selected: Selected::Beat { bar: 2, beat: 1 },
            typing: over("C")
        }
    );
    let tabbed = key(
        &page,
        &Editing {
            selected: Selected::Beat { bar: 1, beat: 2 },
            typing: chord("C"),
        },
        "Tab",
        plain(),
    );
    assert_eq!(tabbed.editing.selected, Selected::Beat { bar: 2, beat: 1 });
    // Nothing typed where nothing is: Space only moves.
    assert_eq!(
        key(
            &page,
            &Editing {
                selected: Selected::Beat { bar: 1, beat: 3 },
                typing: chord("")
            },
            " ",
            plain()
        )
        .action,
        None
    );
}

#[test]
fn backspace_and_escape_while_typing() {
    let page = page();
    let typing = Editing {
        selected: Selected::Beat { bar: 1, beat: 1 },
        typing: chord("Am"),
    };
    assert_eq!(
        key(&page, &typing, "Backspace", plain())
            .editing
            .typing
            .as_ref()
            .map(|t| t.text.as_str()),
        Some("A")
    );
    let dropped = key(&page, &typing, "Escape", plain());
    assert_eq!((dropped.editing, dropped.action), (beat(1, 1), None));
    assert_eq!(key(&page, &beat(1, 1), "Escape", plain()).editing.selected, Selected::Nothing);
}

#[test]
fn ctrl_a_selects_what_is_typed_and_the_next_key_replaces_it() {
    let page = page();
    let typing = Editing {
        selected: Selected::Beat { bar: 1, beat: 1 },
        typing: chord(">4"),
    };
    let all = key(&page, &typing, "a", CTRL).editing;
    assert_eq!(
        all.typing.as_ref().map(|t| (t.text.as_str(), t.selected)),
        Some((">4", true)),
        "Ctrl+A is the field's, not the keymap's"
    );
    let typed = key(&page, &all, "G", plain()).editing;
    assert_eq!(typed.typing.as_ref().map(|t| (t.text.as_str(), t.selected)), Some(("G", false)));
    assert_eq!(
        key(&page, &all, "Backspace", plain()).editing.typing.map(|t| t.text),
        Some(String::new())
    );
    // Pasted: over what is selected, else after it; the first line of it.
    let pasted = key(&page, &all, "Paste:Am7\nC", plain()).editing;
    assert_eq!(pasted.typing.as_ref().map(|t| t.text.as_str()), Some("Am7"));
    let on = key(&page, &pasted, "Paste:/G", plain()).editing;
    assert_eq!(on.typing.map(|t| t.text), Some("Am7/G".into()));
}

#[test]
fn enter_on_a_bar_renames_its_section() {
    let started = key(&page(), &beat(3, 1), "Enter", plain()).editing;
    assert_eq!(
        started.selected,
        Selected::Section(page().section_of(3).expect("bar 3 is in a section"))
    );
    assert_eq!(started.typing.map(|t| t.entry), Some(Entry::SectionName));
}

#[test]
fn delete_rests_a_beat_and_removes_a_bar() {
    let page = page();
    assert_eq!(
        key(&page, &beat(2, 1), "Delete", plain()).action,
        Some(ChartAction::SetRest { bar: 2, beat: 1 })
    );
    assert_eq!(
        key(
            &page,
            &Editing {
                selected: Selected::Bar(2),
                typing: None
            },
            "Delete",
            plain()
        )
        .action,
        Some(ChartAction::RemoveBar { bar: 2 })
    );
    assert_eq!(
        key(
            &page,
            &Editing {
                selected: Selected::Bars { from: 1, to: 2 },
                typing: None
            },
            "Delete",
            plain()
        )
        .action,
        Some(ChartAction::RemoveBars { from: 1, to: 2 })
    );
    let ctrl = key(
        &page,
        &Editing {
            selected: Selected::Bars { from: 2, to: 3 },
            typing: None,
        },
        "Delete",
        CTRL,
    );
    assert_eq!(
        (ctrl.action, ctrl.editing.selected),
        (
            Some(ChartAction::RemoveBars { from: 2, to: 3 }),
            Selected::Bar(page.bars().count() as u32 - 2)
        )
    );
    assert_eq!(
        key(&page, &beat(2, 3), "Delete", CTRL).action,
        Some(ChartAction::RemoveBar { bar: 2 }),
        "Ctrl+Delete: the bar it's in"
    );
}

#[test]
fn a_quote_pushes_a_chord_or_takes_its_push_off() {
    let page = page();
    assert_eq!(
        key(&page, &beat(2, 1), "'", plain()).action,
        Some(ChartAction::SetPush {
            bar: 2,
            beat: 1,
            pushed: true,
            by: Push::Eighth
        })
    );
    assert_eq!(
        key(&page, &beat(2, 3), "'", plain()).action,
        Some(ChartAction::SetPush {
            bar: 2,
            beat: 3,
            pushed: false,
            by: Push::Eighth
        })
    );
    // A double quote is a sixteenth: it takes the eighth's place.
    assert_eq!(
        key(&page, &beat(2, 3), "\"", plain()).action,
        Some(ChartAction::SetPush {
            bar: 2,
            beat: 3,
            pushed: true,
            by: Push::Sixteenth
        })
    );
}

#[test]
fn insert_adds_a_bar_after_and_selects_it() {
    let out = key(&page(), &beat(2, 3), "Insert", plain());
    assert_eq!(out.action, Some(ChartAction::AddBar { after: 2 }));
    assert_eq!(out.editing.selected, Selected::Bar(3));
    let before = key(&page(), &beat(1, 1), "Insert", Held { shift: true, ..plain() });
    assert_eq!(
        before.action,
        Some(ChartAction::InsertBars {
            before: 1,
            bars: String::new()
        })
    );
    assert_eq!(before.editing.selected, Selected::Bar(1), "the new one");
}

#[test]
fn the_status_line_says_where_and_what_is_typed() {
    assert_eq!(status(&ChartPage::default(), &Editing::default()), "Nothing selected");
    assert_eq!(
        status(
            &ChartPage::default(),
            &Editing {
                selected: Selected::Beat { bar: 5, beat: 3 },
                typing: chord("Am")
            }
        ),
        "5.3.00 · chord: Am▏"
    );
    assert_eq!(
        status(
            &ChartPage::default(),
            &Editing {
                selected: Selected::Bars { from: 2, to: 4 },
                typing: None
            }
        ),
        "Bars 2 to 4"
    );
}

#[test]
fn every_gesture_is_listed() {
    assert_eq!(GESTURES.len(), 52);
    let mut names: Vec<&str> = GESTURES.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), GESTURES.len(), "each gesture named once");
}

fn bar_selected(bar: u32) -> Editing {
    Editing {
        selected: Selected::Bar(bar),
        typing: None,
    }
}

#[test]
fn k_types_a_key_from_the_bar_on() {
    let page = page();
    let started = key(&page, &beat(2, 3), "k", plain());
    assert_eq!(
        started.editing,
        Editing {
            selected: Selected::Bar(2),
            typing: Some(Typing {
                entry: Entry::Key,
                text: String::new(),
                selected: false
            })
        }
    );
    let typed = ["b", "b"].iter().fold(started.editing, |e, k| key(&page, &e, k, plain()).editing);
    assert_eq!(
        key(&page, &typed, "Enter", plain()).action,
        Some(ChartAction::SetKey { bar: 2, key: "Bb".into() })
    );
    let blank = Editing {
        selected: Selected::Bar(2),
        typing: Some(Typing {
            entry: Entry::Key,
            text: " ".into(),
            selected: false,
        }),
    };
    assert_eq!(key(&page, &blank, "Enter", plain()).action, None, "no key typed, none put");
}

#[test]
fn ctrl_l_types_a_bar_s_words_afresh() {
    let page = page();
    let started = key(&page, &bar_selected(3), "l", CTRL);
    assert_eq!(
        started.editing.typing,
        Some(Typing {
            entry: Entry::Words,
            text: String::new(),
            selected: false
        }),
        "typed afresh, as a name is"
    );
    let typed = [":", "2", " ", "h", "i"]
        .iter()
        .fold(started.editing, |e, k| key(&page, &e, k, plain()).editing);
    assert_eq!(
        typed.typing.as_ref().map(|t| t.text.as_str()),
        Some(":2 hi"),
        "a space is a space in words"
    );
    assert_eq!(
        key(&page, &typed, "Enter", plain()).action,
        Some(ChartAction::SetLyric {
            bar: 3,
            words: ":2 hi".into()
        })
    );
    let blank = Editing {
        selected: Selected::Bar(3),
        typing: Some(Typing {
            entry: Entry::Words,
            text: String::new(),
            selected: false,
        }),
    };
    assert_eq!(key(&page, &blank, "Enter", plain()).action, None, "nothing typed: the words kept");
    let placed = Editing {
        selected: Selected::Bar(3),
        typing: Some(Typing {
            entry: Entry::Words,
            text: ":3 ".into(),
            selected: false,
        }),
    };
    assert_eq!(
        key(&page, &placed, "Enter", plain()).action,
        None,
        "nor when only their place is there"
    );
    let dash = Editing {
        selected: Selected::Bar(3),
        typing: Some(Typing {
            entry: Entry::Words,
            text: "-".into(),
            selected: false,
        }),
    };
    assert_eq!(
        key(&page, &dash, "Enter", plain()).action,
        Some(ChartAction::SetLyric {
            bar: 3,
            words: String::new()
        }),
        "a lone dash: no words"
    );
}

#[test]
fn a_section_is_selected_by_its_label_and_renamed_by_pressing_it_again_or_enter() {
    let (geometry, page) = (geometry(), page());
    let picked = press(&geometry, &Editing::default(), &["section:2"], plain());
    assert_eq!(
        picked,
        Editing {
            selected: Selected::Section(2),
            typing: None
        }
    );
    let again = press(&geometry, &picked, &["section:2"], plain());
    assert_eq!(
        again.typing,
        Some(Typing {
            entry: Entry::SectionName,
            text: String::new(),
            selected: false
        })
    );
    let entered = key(&page, &picked, "Enter", plain());
    assert_eq!(
        entered.editing.typing,
        Some(Typing {
            entry: Entry::SectionName,
            text: String::new(),
            selected: false
        }),
        "Enter starts afresh, as a press again does"
    );
    let blank = Editing {
        selected: Selected::Section(2),
        typing: Some(Typing {
            entry: Entry::SectionName,
            text: String::new(),
            selected: false,
        }),
    };
    assert_eq!(key(&page, &blank, "Enter", plain()).action, None, "nothing typed: the name kept");
    let typed = Editing {
        selected: Selected::Section(2),
        typing: Some(Typing {
            entry: Entry::SectionName,
            text: "Big Chorus".into(),
            selected: false,
        }),
    };
    assert_eq!(
        key(&page, &typed, "Enter", plain()).action,
        Some(ChartAction::NameSection {
            section: 2,
            name: "Big Chorus".into()
        })
    );
    assert_eq!(key(&page, &picked, "ArrowLeft", CTRL).editing.selected, Selected::Section(1));
    assert_eq!(
        key(&page, &picked, "ArrowRight", CTRL).editing.selected,
        Selected::Section(2),
        "the last stays"
    );
}

#[test]
fn a_section_s_label_dropped_on_another_s_moves_it_there() {
    let geometry = geometry();
    assert_eq!(
        drop(&geometry, "section:2", &["section:1"]),
        Some(ChartAction::MoveSection { section: 2, to: 1 })
    );
    assert_eq!(drop(&geometry, "section:2", &["section:2"]), None, "onto itself: nothing");
    assert_eq!(drop(&geometry, "section:2", &["bar:3"]), None, "onto a bar: nothing");
    assert_eq!(drop(&geometry, "bar:2", &["section:1"]), None, "a bar isn't a section");
}

#[test]
fn the_status_line_names_what_is_typed() {
    let editing = Editing {
        selected: Selected::Section(2),
        typing: Some(Typing {
            entry: Entry::SectionName,
            text: "Tag".into(),
            selected: false,
        }),
    };
    assert_eq!(status(&ChartPage::default(), &editing), "Section 2 · section name: Tag▏");
}

#[test]
fn a_position_is_said_in_words_to_a_screen_reader() {
    assert_eq!(
        in_words("Notes · Eighth note · 4.2.25 · Esc: done"),
        "Notes · Eighth note · bar 4, beat 2.25 · Esc: done"
    );
    assert_eq!(in_words("4.2.00–4.4.50"), "bar 4, beat 2 to bar 4, beat 4.5");
    assert_eq!(in_words("0.1.00, verse 2"), "pickup, beat 1, verse 2");
    let sentence = "bar 30 can't be edited here. Typed: 1.2 at 120.5.";
    assert_eq!(in_words(sentence), sentence);
    assert!(is_position("4.2.25") && is_position("4.2.00–4.4.00") && !is_position("Bar 4") && !is_position("1.2.3"));
}
