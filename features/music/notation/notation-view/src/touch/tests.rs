use super::*;

const HERE: Point = Point { x: 100.0, y: 100.0 };

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn a_finger_that_moves_before_it_rests_scrolls_and_edits_nothing() {
    let mut fingers = Fingers::default();
    let Said::Wait(turn) = fingers.down(&[HERE], 0.0, None) else {
        panic!("waits")
    };
    assert_eq!(fingers.moved(&[at(100.0, 130.0)], 100.0), Said::Nothing);
    assert!(!fingers.are_ours(), "the browser scrolls");
    assert_eq!(fingers.rested(turn), Said::Nothing);
    assert_eq!(fingers.up(0, 300.0), Said::Nothing);
}

#[test]
fn a_finger_that_rests_holds_until_it_lifts() {
    let mut fingers = Fingers::default();
    let Said::Wait(turn) = fingers.down(&[HERE], 0.0, None) else {
        panic!("waits")
    };
    // A tremble is still a rest.
    assert_eq!(fingers.moved(&[at(103.0, 98.0)], 100.0), Said::Nothing);
    assert_eq!(fingers.rested(turn), Said::Rested(HERE));
    assert!(fingers.are_ours());
    assert_eq!(fingers.moved(&[at(100.0, 70.0)], 400.0), Said::Moved(at(0.0, -30.0)));
    assert_eq!(fingers.up(0, 900.0), Said::Lifted);
}

#[test]
fn a_tap_is_a_tap_and_an_old_wait_holds_nothing() {
    let mut fingers = Fingers::default();
    let Said::Wait(old) = fingers.down(&[HERE], 0.0, None) else {
        panic!("waits")
    };
    assert_eq!(fingers.up(0, 50.0), Said::Tapped(HERE));
    fingers.down(&[HERE], 100.0, None);
    assert_eq!(fingers.rested(old), Said::Nothing);
}

/// The page was busy: the wait ended before it heard that the finger lifted,
/// or scrolled, long before.
#[test]
fn a_tap_and_a_scroll_heard_of_late_are_what_they_were() {
    let rested = || {
        let mut fingers = Fingers::default();
        let Said::Wait(turn) = fingers.down(&[HERE], 0.0, None) else {
            panic!("waits")
        };
        assert_eq!(fingers.rested(turn), Said::Rested(HERE));
        fingers
    };
    assert_eq!(rested().up(0, 40.0), Said::Tapped(HERE));
    assert_eq!(rested().up(0, 200.0), Said::Lifted, "a real rest");
    let mut scrolled = rested();
    assert_eq!(scrolled.moved(&[at(100.0, 160.0)], 60.0), Said::Dropped);
    assert!(!scrolled.are_ours(), "the browser scrolls");
    assert_eq!(scrolled.up(0, 90.0), Said::Nothing);
    // Drawn along and back, however soon it is heard of: held.
    let mut held = rested();
    held.moved(&[at(100.0, 60.0)], 300.0);
    assert_eq!(held.up(0, 310.0), Said::Lifted);
    // A handle taken hold of is held at once.
    let mut handle = Fingers::default();
    handle.down(&[HERE], 0.0, Some(End::Last));
    assert_eq!(handle.up(0, 40.0), Said::Lifted);
}

#[test]
fn two_and_three_fingers_tap_together_however_they_land() {
    for count in [2, 3] {
        let mut fingers = Fingers::default();
        let all = [HERE, at(180.0, 100.0), at(240.0, 100.0)];
        for down in 1..=count {
            fingers.down(&all[..down], down as f64 * 20.0, None);
        }
        for left in (1..count).rev() {
            assert_eq!(fingers.up(left, 150.0), Said::Nothing);
        }
        assert_eq!(fingers.up(0, 160.0), Said::TappedBy(count));
    }
}

#[test]
fn two_fingers_that_move_pinch_and_undo_nothing() {
    let mut fingers = Fingers::default();
    fingers.down(&[HERE], 0.0, None);
    fingers.down(&[HERE, at(200.0, 100.0)], 10.0, None);
    let said = fingers.moved(&[at(50.0, 100.0), at(250.0, 100.0)], 100.0);
    assert_eq!(
        said,
        Said::Pinched {
            by: 2.0,
            from: at(150.0, 100.0),
            to: at(150.0, 100.0)
        }
    );
    assert_eq!(fingers.up(1, 100.0), Said::PinchEnded);
    assert_eq!(
        fingers.moved(&[at(90.0, 180.0)], 100.0),
        Said::Nothing,
        "the finger left does nothing"
    );
    assert_eq!(fingers.up(0, 120.0), Said::Nothing);
}

#[test]
fn a_second_finger_or_the_browser_drops_what_one_held() {
    let mut fingers = Fingers::default();
    let Said::Wait(turn) = fingers.down(&[HERE], 0.0, None) else {
        panic!("waits")
    };
    fingers.rested(turn);
    assert_eq!(fingers.down(&[HERE, at(200.0, 100.0)], 300.0, None), Said::Dropped);
    let mut fingers = Fingers::default();
    assert_eq!(fingers.down(&[HERE], 0.0, Some(End::Last)), Said::Grabbed(End::Last, HERE));
    assert_eq!(fingers.cancelled(), Said::Dropped);
}

const CHART: &str = "S\n120bpm 4/4 #G\n\nVS 4\nG\nD\nEm\nC\n";

fn entering() -> Context {
    let mut context = Context {
        model: Some(std::rc::Rc::new(Model::read(CHART).expect("reads"))),
        ..Context::default()
    };
    context.input.state.mode = Mode::NoteName;
    context.input.state.target = Target::Notes;
    context
}

/// What `action` wrote, read by the next key.
fn written(context: &mut Context, action: Option<ChartAction>) -> String {
    let Some(ChartAction::SetChartText { text }) = action else {
        panic!("an edit")
    };
    context.model = Some(std::rc::Rc::new(Model::read(&text).expect("reads")));
    text
}

#[test]
fn a_piano_key_is_spelled_in_the_key_and_entered_at_its_own_octave() {
    let score = Model::read(CHART).expect("reads").score;
    let named = |midi| spelled(&score, 0, midi).name();
    assert_eq!(
        [named(60), named(66), named(67), named(61)],
        ["C4", "F♯4", "G4", "C♯4"].map(str::to_owned)
    );
    let mut context = entering();
    for (n, midi) in [66, 78, 65].into_iter().enumerate() {
        let action = play(&mut context, midi, false);
        written(&mut context, action);
        let bar = &context.model.as_ref().expect("read").score.bars[0];
        assert_eq!(bar.events[n].pitch().map(Pitch::midi), Some(midi));
    }
}

#[test]
fn a_joined_piano_key_makes_a_chord_of_the_note_before_it() {
    let mut context = entering();
    for (midi, joined) in [(67, false), (71, true), (74, true)] {
        let action = play(&mut context, midi, joined);
        written(&mut context, action);
    }
    let bar = &context.model.as_ref().expect("read").score.bars[0];
    let mut notes: Vec<i32> = bar.events[0].notes().into_iter().map(Pitch::midi).collect();
    notes.sort_unstable();
    assert_eq!(notes, [67, 71, 74]);
    assert_eq!(
        context.input.state.cursor.tick, TICKS_PER_QUARTER,
        "the next note goes after the chord"
    );
}

#[test]
fn a_joined_key_on_a_rest_enters_a_note_of_the_length_chosen() {
    let mut context = entering();
    let beat_3 = Pos {
        bar: 0,
        tick: 2 * TICKS_PER_QUARTER,
    };
    (context.input.state.cursor, context.input.state.selected) = (beat_3, Some(beat_3));
    let length = context.input.state.duration;
    let action = play(&mut context, 67, true);
    written(&mut context, action);
    let bars = &context.model.as_ref().expect("read").score.bars;
    let entered = bars[0].index_at(beat_3.tick).map(|n| bars[0].events[n]).expect("a note on beat 3");
    assert_eq!((entered.pitch().map(Pitch::midi), entered.duration), (Some(67), length));
    assert!(
        bars[1].events.iter().all(|event| event.notes().is_empty()),
        "nothing over the barline"
    );
}

#[test]
fn a_piano_key_in_the_second_voice_is_the_key_pressed_after_a_sharp_in_the_first() {
    let mut context = entering();
    let action = play(&mut context, 61, false);
    written(&mut context, action);
    context.input.state.voice = 1;
    context.input.state.selected = None;
    context.input.state.cursor = Pos {
        bar: 0,
        tick: TICKS_PER_QUARTER,
    };
    let action = play(&mut context, 60, false);
    written(&mut context, action);
    let bar = &context.model.as_ref().expect("read").score.voice_bars(1)[0];
    let entered: Vec<i32> = bar.events.iter().flat_map(|event| event.notes()).map(Pitch::midi).collect();
    assert_eq!(entered, [60], "C, not the C sharp of voice 1");
}

const TICKS_PER_QUARTER: u32 = keyflow_lang::edit::TICKS_PER_WHOLE / 4;

fn anchors() -> Geometry {
    use tool::Value;
    let bar = |n: u32| {
        let left = f64::from(n - 1) * 100.0;
        [
            Anchor::new(
                format!("bar:{n}"),
                "bar",
                Rect {
                    x: left,
                    y: 100.0,
                    w: 100.0,
                    h: 16.0,
                },
            )
            .with("number", Value::Num(f64::from(n))),
            Anchor::new(
                format!("chord:{n}.0"),
                "chord",
                Rect {
                    x: left + 4.0,
                    y: 76.0,
                    w: 12.0,
                    h: 12.0,
                },
            )
            .with("bar", Value::Num(f64::from(n)))
            .with("beat", Value::Num(1.0)),
        ]
    };
    Geometry {
        view: "keyflow".into(),
        anchors: (1..=4).flat_map(bar).collect(),
        ..Geometry::default()
    }
}

fn reading() -> Context {
    let bars = (1..=4)
        .map(|number| chart::PageBar {
            number,
            meter: (4, 4),
            ..chart::PageBar::default()
        })
        .collect();
    let page = chart::ChartPage {
        sections: vec![chart::PageSection {
            name: "Verse".into(),
            bars,
        }],
        ..chart::ChartPage::default()
    };
    Context {
        page,
        model: Some(std::rc::Rc::new(Model::read(CHART).expect("reads"))),
        ..Context::default()
    }
}

#[test]
fn a_slow_tap_is_a_tap_and_a_rest_that_reaches_further_isnt() {
    let geometry = anchors();
    let (mut context, reach) = (reading(), 22.0);
    // In bar 2, clear of its chord.
    let held = Held::begin(&mut context, &geometry, at(160.0, 108.0), reach).expect("it holds the bar");
    assert!(
        matches!(context.editing.selected, Selected::Bar(_)),
        "{:?}",
        context.editing.selected
    );
    assert!(held.only_tapped(&context, (2.0, 1.0)));
    assert!(!held.only_tapped(&context, (40.0, 0.0)), "drawn along");
    // Rested elsewhere with a bar selected: to there from it.
    let far = Held::begin(&mut context, &geometry, at(360.0, 108.0), reach).expect("it holds");
    assert!(
        matches!(context.editing.selected, Selected::Bars { .. }),
        "{:?}",
        context.editing.selected
    );
    assert!(!far.only_tapped(&context, (0.0, 0.0)));
}

#[test]
fn a_chord_held_is_carried_to_the_beat_under_the_finger() {
    let (mut context, geometry) = (reading(), anchors());
    let mut held = Held::begin(&mut context, &geometry, at(10.0, 90.0), 20.0).expect("holds the chord");
    assert_eq!(held, Held::Chord { from: (1, 1), to: (1, 1) });
    held.moved(&mut context, &geometry, at(150.0, 0.0), 1.0);
    assert_eq!(
        held.clone().lifted(&mut context, None),
        Made::ChordMoved { from: (1, 1), to: (2, 3) }
    );
    // Back where it was: nothing.
    held.moved(&mut context, &geometry, at(2.0, 0.0), 1.0);
    assert_eq!(held.lifted(&mut context, None), Made::Nothing);
}

#[test]
fn a_finger_is_told_no_keys() {
    assert_eq!(
        without_keys("Notes · Eighth note · 4.1.00 · A–G enter · Y: chords · Esc: done"),
        "Notes · Eighth note · 4.1.00"
    );
    assert_eq!(without_keys("Normal mode · Bars 2 to 3"), "Bars 2 to 3");
}

#[test]
fn a_handle_draws_the_selection_along_and_the_other_end_stays() {
    let (mut context, geometry) = (reading(), anchors());
    context.editing.selected = Selected::Bars { from: 2, to: 3 };
    let ends = handles(&context, &geometry);
    assert_eq!(handle_at(ends, at(302.0, 126.0), 1.0), Some(End::Last));
    assert_eq!(handle_at(ends, at(250.0, 108.0), 1.0), None);
    assert_eq!(handle_at(ends, at(302.0, 112.0), 1.0), None, "a note on the staff over it");
    let mut held = Held::grab(&context, End::First, at(100.0, 90.0)).expect("grabs");
    held.moved(&mut context, &geometry, at(-60.0, 10.0), 1.0);
    assert_eq!(context.editing.selected, Selected::Bars { from: 1, to: 3 });
}

#[test]
fn the_page_held_near_goes_along_only_when_the_place_leaves_the_middle() {
    // A view 390 wide, scrolled to 200: a place well within it stays.
    assert!((brought_across(340.0, 200.0, 390.0, false, 0.0) - 200.0).abs() < 0.01);
    // At its right edge: brought a little left of the middle.
    let to = brought_across(570.0, 200.0, 390.0, false, 0.0);
    assert!((570.0 - to - 156.0).abs() < 0.01, "{to}");
    // Just come nearer: there too, wherever it was.
    assert!((brought_across(340.0, 200.0, 390.0, true, 0.0) - 184.0).abs() < 0.01);
    assert!(brought_across(30.0, 0.0, 390.0, true, 0.0).abs() < 0.01, "never before the page");
    // The chord just written, a bar of 190 before the caret, is still seen.
    let to = brought_across(570.0, 200.0, 390.0, false, 190.0);
    assert!((570.0 - to - 190.0).abs() < 0.01, "{to}");
}

#[test]
fn the_bar_written_and_the_one_before_it_are_seen_whole() {
    // Seen already: the page stays under the finger.
    assert_eq!(brought_whole((40.0, 380.0), 10.0, 393.0), Some(10.0));
    // The next bar begun: as far as shows it, the one before still there.
    assert_eq!(brought_whole((210.0, 550.0), 10.0, 393.0), Some(165.0));
    // Gone back to: as far as shows the one before.
    assert_eq!(brought_whole((40.0, 380.0), 300.0, 393.0), Some(32.0));
    assert_eq!(brought_whole((4.0, 200.0), 300.0, 393.0), Some(0.0), "never before the page");
    assert_eq!(brought_whole((0.0, 500.0), 0.0, 393.0), None, "wider than the view");
}

#[test]
fn a_section_is_shown_whole_long_ones_smaller_short_ones_larger() {
    let text = "Song - Test\n#C 120bpm 4/4\n\nVS 4\nC F G C\n\nCH 8\nF G C F | G C F G\n";
    let geometry = crate::engraving::engrave(text, 1, crate::engraving::Room::strip(402.0, 500.0))
        .unwrap()
        .geometry;
    // From anything in it, and its name: the same place, every bar in it.
    let chorus = section_of(&geometry, Selected::Section(2)).unwrap();
    for selected in [
        Selected::Bar(5),
        Selected::Beat { bar: 12, beat: 2 },
        Selected::Bars { from: 6, to: 7 },
    ] {
        assert_eq!(section_of(&geometry, selected), Some(chorus), "{selected:?}");
    }
    for bar in 5..=12 {
        let on = gesture::rect_of(&geometry, Selected::Bar(bar)).unwrap();
        assert!(on.y >= chorus.y && on.y + on.h <= chorus.y + chorus.h, "bar {bar}");
    }
    let verse = section_of(&geometry, Selected::Bar(1)).unwrap();
    assert!(verse.y + verse.h <= chorus.y + 1.0);
    assert_eq!(section_of(&geometry, Selected::Nothing), None);
    let of = |w, h| section_near(Rect { x: 0.0, y: 0.0, w, h }, (402.0, 300.0));
    assert_eq!(of(390.0, 200.0), 1.0, "as it's read");
    assert_eq!(of(390.0, 320.0), 0.75, "a long one whole");
    assert_eq!(of(390.0, 900.0), 0.75, "one that can't be, as small as reads");
    assert_eq!(of(180.0, 80.0), 2.0, "a short one large");
}

#[test]
fn the_page_comes_no_nearer_than_shows_two_bars_of_the_line() {
    let run = "C m{ C:416 D E F G A B C:5 B:4 A G F E D C D }";
    let texts = [
        "New - Test\n#C 120bpm 4/4\n\nVS 4\nC F G C\n".to_owned(),
        format!("Full - Test\n#C 100bpm 4/4\n\nVS 8\nC {run} G C\nF {run} {run} G\n"),
    ];
    for text in &texts {
        for width in [375.0, 393.0, 430.0, 852.0] {
            let geometry = crate::engraving::engrave(text, 1, crate::engraving::Room::strip(width, 500.0))
                .unwrap()
                .geometry;
            for bar in 1..=geometry.of_kind("bar").count() as u32 {
                let near = near_enough(&geometry, 11.0)
                    .unwrap_or(1.0)
                    .min(two_bars_near(&geometry, bar, width).unwrap());
                assert!(near >= 1.0);
                let (left, right) = being_written(&geometry, bar).unwrap();
                let bars = (left * near, right * near);
                let at = brought_whole(bars, 0.0, width).unwrap_or_else(|| panic!("bar {bar} at {width}, {near}: {bars:?}"));
                assert!(bars.0 >= at && bars.1 <= at + width, "bar {bar} at {width}");
            }
        }
    }
}

#[test]
fn a_page_let_go_of_is_seen_from_its_top_again() {
    // Near, scrolled past its title: the whole line back, and the title.
    assert!(gone_back(60.0, 500.0, 2.0, 1.0).abs() < 0.01);
    assert!(gone_back(300.0, 390.0, 2.0, 1.0) >= 0.0);
    // Far down a long one: about the middle of what was seen.
    assert!((gone_back(4000.0, 500.0, 2.0, 1.0) - 1875.0).abs() < 0.01);
    // Nearer: from the corner it was at.
    assert!((gone_back(60.0, 500.0, 1.0, 2.0) - 60.0).abs() < 0.01);
}

#[test]
fn a_wait_that_took_far_longer_says_the_page_was_busy() {
    assert!(!was_busy(HOLD, 181));
    assert!(!was_busy(HOLD, 200));
    assert!(was_busy(HOLD, 260));
    assert!(was_busy(CATCH_UP, 300));
}
