use super::*;

fn change(place: &str, held: Held, does: &str) -> MouseBinding {
    MouseBinding {
        place: place.into(),
        held: held.modifiers(),
        does: does.into(),
    }
}

#[test]
fn the_factorys_a_drag_adjusts_shift_fine_and_a_double_click_resets_or_types() {
    let map = ValueBindings::default();
    for place in Place::ALL {
        assert_eq!(map.drag(place, Held::NONE), Some(Does::Adjust), "{place:?}");
    }
    assert_eq!(map.drag(Place::MixerFader, Held::SHIFT), Some(Does::AdjustFine));
    assert_eq!(map.drag(Place::ProgressScrub, Held::SHIFT), None, "a scrub has no fine");
    let alt = Held { alt: true, ..Held::NONE };
    assert_eq!(
        [Place::MixerFader, Place::MixerPan].map(|place| map.drag(place, alt)),
        [Some(Does::AdjustAlone); 2],
        "Alt leaves the group"
    );
    assert_eq!(map.drag(Place::MixerKnob, alt), None, "a trim has no group to leave");
    assert_eq!(map.double_click(Place::MixerFader, Held::NONE), Some(Does::Reset));
    assert_eq!(
        map.double_click(Place::MixerFader, Held { alt: true, ..Held::NONE }),
        Some(Does::TypeValue)
    );
    assert_eq!(
        map.double_click(Place::TitleTempo, Held::NONE),
        Some(Does::Reset),
        "the tempo back to the song's"
    );
    assert_eq!(
        map.double_click(Place::TitleTempo, Held { alt: true, ..Held::NONE }),
        Some(Does::TypeValue),
        "Alt types it"
    );
    assert_eq!(map.double_click(Place::TitleRate, Held::NONE), Some(Does::Reset), "1×");
    assert_eq!(map.double_click(Place::ProgressScrub, Held::NONE), None);
    assert!(
        map.bindings.iter().all(|b| b.place.offers().contains(&b.does)),
        "every factory binding is one its place offers"
    );
}

#[test]
fn your_changes_go_over_the_factorys_by_gesture_and_the_arrangements_are_left_alone() {
    let changes = [
        change("mixer.fader", Held::CTRL, "drag.adjust_fine"),
        change("mixer.fader", Held::SHIFT, UNBOUND),
        change("title.tempo.double_click", Held::CTRL, "double_click.type_value"),
        change("progress.scrub.double_click", Held::NONE, "double_click.reset"),
        change("mixer.pan", Held::NONE, "drag.teleport"),
        change("item", Held::NONE, "drag.move_item"),
    ];
    let (map, unapplied) = ValueBindings::default().with(&changes);
    let map_for_later = map.clone();
    assert_eq!(map.drag(Place::MixerFader, Held::CTRL), Some(Does::AdjustFine), "fine is Ctrl now");
    assert_eq!(map.drag(Place::MixerFader, Held::SHIFT), None, "and not Shift");
    assert_eq!(
        map.double_click(Place::TitleTempo, Held::CTRL),
        Some(Does::TypeValue),
        "a double click bound"
    );
    assert_eq!(
        map.drag(Place::TitleTempo, Held::CTRL),
        None,
        "and no drag on the same keys with it"
    );
    let (both, _) = map_for_later.with(&[change("title.tempo", Held::CTRL, "drag.adjust_fine")]);
    assert_eq!(
        both.double_click(Place::TitleTempo, Held::CTRL),
        Some(Does::TypeValue),
        "a drag bound on the same keys leaves the double click be"
    );
    assert_eq!(both.drag(Place::TitleTempo, Held::CTRL), Some(Does::AdjustFine));
    assert_eq!(
        map.double_click(Place::TitleTempo, Held::NONE),
        Some(Does::Reset),
        "the factory's stays"
    );
    let why: Vec<&str> = unapplied.iter().map(|u| u.why).collect();
    assert_eq!(
        why,
        ["that control can't do that", "no such behaviour for a value control"],
        "the arrangement's `item` isn't ours to judge"
    );
}

#[test]
fn names_read_back() {
    for place in Place::ALL {
        assert_eq!(Place::named(place.name()), Some(place));
    }
    for does in Does::ALL {
        assert_eq!(Does::named(does.name()), Some(does));
    }
    for place in Place::ALL {
        for trigger in [Trigger::Drag, Trigger::DoubleClick] {
            assert_eq!(Place::with_trigger(&place.name_for(trigger)), Some((place, trigger)));
        }
    }
    let places = ValueBindings::places();
    assert!(
        places
            .iter()
            .any(|(name, offers)| name == "mixer.fader.double_click" && offers.contains(&"double_click.reset".to_owned()))
    );
    assert!(
        !places.iter().any(|(name, _)| name == "progress.scrub.double_click"),
        "nothing to double-click there"
    );
    assert!(ValueBindings::default().rows().iter().all(|row| ValueBindings::owns(&row.place)));
    assert_eq!(ValueBindings::default().rows().len(), ValueBindings::default().bindings.len());
}

#[test]
fn a_fine_drag_moves_ten_times_less_for_the_same_travel() {
    assert_eq!(steps(40.0, 4.0, Does::Adjust), 10);
    assert_eq!(steps(40.0, 4.0, Does::AdjustFine), 1);
    assert_eq!(steps(-8.0, 4.0, Does::Adjust), -2, "down is back");
    assert!((moved(0.5, 100.0, 0.001, Does::Adjust, (0.0, 1.0)) - 0.6).abs() < 1e-12);
    assert!((moved(0.5, 100.0, 0.001, Does::AdjustFine, (0.0, 1.0)) - 0.51).abs() < 1e-12);
    assert_eq!(moved(0.9, 1000.0, 0.001, Does::Adjust, (0.0, 1.0)), 1.0, "kept in range");
}

#[test]
fn a_tempo_is_written_with_the_decimals_it_has() {
    let written = [160.0, 127.5, 97.25, 200.0 / 3.0, 119.999].map(tempo_text);
    assert_eq!(written, ["160", "127.5", "97.25", "66.67", "120"]);
}
