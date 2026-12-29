//! Nothing is heard of a macro until it leaves the place it starts at, and it
//! goes back there to the last bit. On every set there is.

use super::*;

#[test]
fn putting_a_macro_in_changes_no_effect() {
    let sets = Sets::factory();
    for (set, song) in busy_with_each(&sets) {
        let offered = song.page(&sets, "Kick").cells;
        for cell in offered.iter().filter(|cell| cell.adds.is_none()) {
            let mut put = song.clone();
            let knob = cell.knob.clone();
            put.does(put.owner("Kick"), ChainAction::PutMacro { knob, at: None });
            let changed = differences(&song, &put, 0.0);
            assert!(changed.is_empty(), "{set}, {}: {changed:?}", cell.knob.name);
        }
    }
}

/// What it writes there is what was written, or the default the effect was
/// on: a band that is off stays off.
#[test]
fn turned_to_where_it_stands_it_writes_what_was_there() {
    let sets = Sets::factory();
    for (set, song) in busy_with_each(&sets) {
        let before = song.values();
        let default = |key: &str| {
            let (block, id) = key.split_once('/')?;
            let (_, _, block) = song.project.effects.block(block.parse().ok()?)?;
            sets.value(block, id)
        };
        let offered = song.page(&sets, "Kick").cells;
        for cell in offered.iter().filter(|cell| cell.adds.is_none()) {
            let after = song.turned("Kick", cell, cell.knob.value.get()).values();
            assert!(before.keys().all(|key| after.contains_key(key)));
            for (key, now) in after {
                let was = before.get(&key).copied().or_else(|| default(&key));
                assert_eq!(
                    was.map(f64::to_bits),
                    Some(now.to_bits()),
                    "{set}, {}: {key} {was:?} {now}",
                    cell.knob.name
                );
            }
        }
    }
}

#[test]
fn turned_up_and_back_every_value_is_what_it_was_to_the_last_bit() {
    let sets = Sets::factory();
    for (set, song) in busy_with_each(&sets) {
        for cell in &song.page(&sets, "Kick").cells {
            let (name, place) = (&cell.knob.name, cell.knob.value.get());
            // (Beside one that only stood there: an effect may have come in.)
            let stood = song.turned("Kick", cell, place);
            for to in [0.0, 1.0] {
                let back = song.turned("Kick", cell, to).moved_to("Kick", name, place);
                let changed = differences(&stood, &back, 0.0);
                assert!(changed.is_empty(), "{set}, {name} to {to}: {changed:?}");
            }
        }
    }
}

/// Every macro of a set turned up, one after the other, and then each back:
/// several may move one level, so each has to take back only its own.
#[test]
fn macros_can_be_turned_in_any_order() {
    let sets = Sets::factory();
    let mut wrong = Vec::new();
    for (set, song) in busy_with_each(&sets) {
        // Beside a song in which each only stood where it was.
        let (mut stood, mut up) = (song.clone(), song.clone());
        let mut places = Vec::new();
        for origin in origins(&song.page(&sets, "Kick")) {
            let [still, turned] = [&stood, &up].map(|song| {
                let mut cells = song.page(&sets, "Kick").cells.into_iter();
                cells.find(|cell| cell.knob.origin == origin)
            });
            let (Some(still), Some(turned)) = (still, turned) else {
                wrong.push(format!("{set}: {origin} is gone from the page"));
                continue;
            };
            stood = stood.turned("Kick", &still, still.knob.value.get());
            places.push((turned.knob.name.clone(), turned.knob.rest().get()));
            up = up.turned("Kick", &turned, 1.0);
        }
        let back = places.iter().fold(up, |song, (name, place)| song.moved_to("Kick", name, *place));
        // Turning a band on can change which free band another macro
        // takes. Compare every written parameter against the effective
        // default on the other side, including the band's on/off switch.
        let (mut a, mut b) = (stood.values(), back.values());
        let keys: BTreeSet<_> = a.keys().chain(b.keys()).cloned().collect();
        for (song, values) in [(&stood, &mut a), (&back, &mut b)] {
            for key in &keys {
                if !values.contains_key(key) {
                    let (block, id) = key.split_once('/').expect("a parameter");
                    let (_, _, block) = song.project.effects.block(block.parse().expect("a block")).expect("same effect");
                    values.insert(key.clone(), sets.value(block, id).expect("known default"));
                }
            }
        }
        let changed = compare(a, b, 1e-6);
        wrong.extend((!changed.is_empty()).then(|| format!("{set}: {changed:?}")));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A page is a surface a hand finds its way on without looking.
#[test]
fn turning_one_leaves_every_macro_where_it_is_on_the_page() {
    let sets = Sets::factory();
    let mut wrong = Vec::new();
    for (set, song) in busy_with_each(&sets) {
        let page = song.page(&sets, "Kick");
        for cell in &page.cells {
            for to in [0.0, 1.0] {
                let after = song.turned("Kick", cell, to).page(&sets, "Kick");
                let is_same = origins(&after) == origins(&page);
                wrong.extend((!is_same).then(|| format!("{set}, {} to {to}: {:?}", cell.knob.origin, names(&after))));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_macro_stays_in_its_group_while_it_is_turned() {
    let sets = sets();
    let mut song = song()
        .track("Kick")
        .effect("eq", &[])
        .effect("comp", &[("threshold", -20.0), ("attack", 6.0), ("release", 150.0)]);
    song.turn(&sets, "Kick", "Weight", 0.1);
    song.turn(&sets, "Kick", "Punch", 0.0);
    let page = song.page(&sets, "Kick");
    for name in ["Weight", "Mud", "Punch"] {
        assert_eq!(page.cell(name).expect(name).phase, Some(Phase::Tone), "{name}");
    }
}

#[test]
fn the_knob_stands_where_the_first_value_lies() {
    let sets = sets();
    let song = song().track("Kick").effect("comp", &[("threshold", -20.0)]);
    let punch = song.cell(&sets, "Kick", "Punch");
    // From 0 dB, 12 further down than now.
    assert_eq!(punch.knob.value.get(), 20.0 / 32.0);
    assert_eq!(punch.knob.rest(), punch.knob.value);
    let threshold = |to: f64| song.turned("Kick", &punch, to).value("1", "threshold").expect("written");
    assert_eq!([threshold(0.0), threshold(1.0)], [0.0, -32.0]);
}

/// The other values go through what they are on at that same place.
#[test]
fn what_else_it_moves_goes_the_same_way() {
    let sets = sets();
    let song = song()
        .track("Kick")
        .effect("comp", &[("threshold", -20.0), ("attack", 10.0), ("makeup", 2.0)]);
    let punch = song.cell(&sets, "Kick", "Punch");
    let up = song.turned("Kick", &punch, 1.0);
    let down = song.turned("Kick", &punch, 0.0);
    let ends = |id: &str| [down.value("1", id), up.value("1", id)].map(|value| value.expect("written"));
    let [soft, hard] = ends("makeup");
    assert!(close(soft, 0.0) && close(hard, 5.0), "{soft} {hard}");
    let [soft, hard] = ends("attack");
    assert!((soft - 7.0).abs() < 1e-4 && (hard - 16.0).abs() < 1e-4, "{soft} {hard}");
}

/// A recipe that says where its knob rests stands there, however the value
/// lies between the ends.
#[test]
fn one_with_a_place_of_its_own_stands_there() {
    let mut sets = sets();
    let mut held = sets.recipe("punch").expect("there").clone();
    (held.id, held.name) = ("held".to_owned(), "Held".to_owned());
    held.rest = Some(0.5);
    held.moves.truncate(1);
    held.moves[0].off = None;
    held.moves[0].by = vec![4.0, -12.0];
    sets.recipes.push(held);
    sets.add("kick", "name Kick\nprofiles (kick)\nmacros (held)").expect("it reads");
    for now in [-3.0, -20.0, -58.0] {
        let song = song().track("Kick").effect("comp", &[("threshold", now)]);
        let cell = song.cell(&sets, "Kick", "Held");
        assert_eq!(cell.knob.value.get(), 0.5);
        let threshold = |to: f64| song.turned("Kick", &cell, to).value("1", "threshold").expect("written");
        assert_eq!(threshold(0.5), now);
        // As far as the compressor's threshold goes.
        assert!(close(threshold(0.0), (now + 4.0).min(0.0)), "{now}");
        assert!(close(threshold(1.0), (now - 12.0).max(-60.0)), "{now}");
    }
}

/// It reads 100 % there, however much of it there is: up it goes to all of it.
#[test]
fn a_reverb_stands_in_the_middle_as_it_is_now() {
    let sets = sets();
    for (now, most) in [(0.2, 0.4), (0.7, 1.0)] {
        let song = song().track("Kick").effect("reverb", &[("mix", now), ("decay", 0.6)]);
        let reverb = song.cell(&sets, "Kick", "Reverb");
        let mix = |to: f64| song.turned("Kick", &reverb, to).value("1", "mix").expect("written");
        assert!(close(mix(0.0), 0.0) && close(mix(1.0), most), "{now}");
        assert!(close(reverb.knob.value.get(), 0.5), "{now}: {:?}", reverb.knob.value);
    }
}

/// Also one whose first turn brings its EQ in: with a cut and nothing else
/// on it, that EQ would be there to rescue.
#[test]
fn a_macro_that_brings_its_effect_in_stays_in_its_group() {
    let sets = sets();
    for (name, to) in [("Weight", 0.3), ("Low cut", 0.4), ("Punch", 0.4), ("Drive", 0.6)] {
        let mut song = song().track("Kick");
        let before = song.cell(&sets, "Kick", name).phase;
        song.turn(&sets, "Kick", name, to);
        assert_eq!(song.cell(&sets, "Kick", name).phase, before, "{name}");
    }
}

#[test]
fn instrument_macros_start_in_the_middle_and_restore_the_mix() {
    let sets = Sets::factory();
    for (track, effect, name) in [
        ("Kick", "eq", "Weight"),
        ("Snare", "eq", "Crack"),
        ("Bass", "bass-channel", "Growl"),
        ("Rhythm", "eq", "Chug"),
    ] {
        let original = song().track(track).effect(effect, &[]);
        let cell = original.cell(&sets, track, name);
        assert_eq!(cell.knob.rest().get(), 0.5, "{name}");
        let middle = original.turned(track, &cell, 0.5);
        for end in [0.0, 1.0] {
            let turned = original.turned(track, &cell, end);
            assert!(!differences(&middle, &turned, 0.0).is_empty(), "{name} at {end}");
            let restored = turned.moved_to(track, name, 0.5);
            assert!(differences(&middle, &restored, 0.0).is_empty(), "{name} at {end}");
        }
    }
}
