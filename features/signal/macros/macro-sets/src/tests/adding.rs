//! Macros of effects that aren't there: they come in with the first turn, in
//! the place their phase has.

use super::*;

#[test]
fn a_track_with_nothing_on_it_is_offered_macros_at_nothing() {
    let sets = sets();
    let song = song().track("Kick");
    let punch = song.cell(&sets, "Kick", "Punch");
    assert_eq!(punch.knob.value.get(), 0.0);
    assert!(!punch.is_stored && !punch.is_off);
    let added = punch.adds.as_ref().expect("a compressor");
    assert_eq!((added.layer.as_str(), added.at), (MAIN, 0));
    assert_eq!(crate::library::effect_of(&added.block), Some("comp"));
    // Of what isn't there nothing is moved that would need it.
    let page = song.page(&sets, "Kick");
    assert!(page.cell("Even").is_none() && page.cell("Duck").is_none());
    assert!(song.project.effects.chains().is_empty(), "looking puts nothing in");
}

#[test]
fn the_first_turn_puts_the_effect_in_where_its_phase_goes() {
    let sets = sets();
    let mut song = song().track("Kick").effect("gate", &[]).effect("reverb", &[("mix", 0.2)]);
    let before = song.page(&sets, "Kick");
    let next = song.project.next_block().to_string();
    song.turn(&sets, "Kick", "Punch", 0.5);
    assert_eq!(song.effects("Kick"), ["gate", "comp", "reverb"]);
    assert_eq!(song.blocks("Kick", "comp"), [next.clone()]);
    // 12 dB at the most, so half of it.
    assert_eq!(song.value(&next, "threshold"), Some(-6.0));
    let chain = song.chain("Kick");
    assert_eq!(chain.macros.len(), 1);
    assert_eq!(chain.macros[0].value.get(), 0.5);
    assert!(chain.macros[0].targets.iter().all(|target| target.block == next));
    let after = song.page(&sets, "Kick");
    assert_eq!(origins(&after), origins(&before), "once, and in the same place");
    let punch = after.cell("Punch").expect("there");
    assert!(punch.is_stored && punch.adds.is_none());
    assert_eq!(punch.knob.value.get(), 0.5);
}

/// The next turn moves the effect that came in, and adds no other.
#[test]
fn it_comes_in_once() {
    let sets = sets();
    let mut song = song().track("Kick");
    for to in [0.3, 0.8, 0.0, 1.0] {
        song.turn(&sets, "Kick", "Drive", to);
    }
    assert_eq!(song.effects("Kick"), ["saturation"]);
    assert_eq!(song.chain("Kick").macros.len(), 1);
}

/// One that is never quite nothing is there switched off, until it's turned.
#[test]
fn turned_back_to_nothing_it_is_switched_off() {
    let sets = sets();
    let mut song = song().track("Kick");
    song.turn(&sets, "Kick", "Peaks", 0.4);
    let id = song.blocks("Kick", "limiter")[0].clone();
    assert_eq!(song.value(&id, BYPASS), Some(0.0));
    song.turn(&sets, "Kick", "Peaks", 0.0);
    assert_eq!(song.value(&id, BYPASS), Some(1.0));
    song.turn(&sets, "Kick", "Peaks", 0.4);
    assert_eq!(song.value(&id, BYPASS), Some(0.0));
}

#[test]
fn whatever_plays_the_track_stays_in_front() {
    let sets = sets();
    let mut song = song().track("Kick").effect("sampler", &[]).effect("reverb", &[]);
    song.turn(&sets, "Kick", "Gate", 0.5);
    song.turn(&sets, "Kick", "Punch", 0.5);
    assert_eq!(song.effects("Kick"), ["sampler", "gate", "comp", "reverb"]);
}

#[test]
fn everything_put_in_is_in_the_order_of_the_mix() {
    let sets = Sets::factory();
    for set in sets.iter() {
        let mut song = song().track("Any").chosen(&set.id);
        for origin in origins(&song.page(&sets, "Any")) {
            let page = song.page(&sets, "Any");
            let cell = page.cells.iter().find(|cell| cell.knob.origin == origin);
            let Some(cell) = cell.filter(|cell| cell.adds.is_some()) else {
                continue;
            };
            song = song.turned("Any", cell, 0.5);
        }
        let folders = sets.folders(song.chain("Any"));
        assert!(folders.is_in_order, "{}: {:?}", set.id, song.effects("Any"));
        assert!(folders.all.iter().all(|folder| folder.phase.is_some()), "{}: {folders:?}", set.id);
    }
}

#[test]
fn a_region_puts_an_eq_in_and_the_others_use_it() {
    let sets = sets();
    let mut song = song().track("Kick");
    assert!(song.cell(&sets, "Kick", "Weight").adds.is_some());
    song.turn(&sets, "Kick", "Weight", 0.75);
    assert!(song.cell(&sets, "Kick", "Knock").adds.is_none());
    song.turn(&sets, "Kick", "Knock", 0.25);
    assert_eq!(song.effects("Kick"), ["eq"]);
    let bands = ["Weight", "Knock"].map(|name| song.cell(&sets, "Kick", name).shown.and_then(|shown| shown.band));
    assert!(bands[0].is_some() && bands[0] != bands[1], "{bands:?}");
}
