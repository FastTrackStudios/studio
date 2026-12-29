//! Macros a track has, beside what it is still offered.

use signal::Macro;

use super::*;

fn kick() -> Song {
    song().track("Kick").effect("comp", &[("threshold", -20.0)])
}

/// Where on its page the macro made from `origin` is.
fn place(page: &Page, origin: &str) -> Option<usize> {
    page.cells.iter().position(|cell| cell.knob.origin == origin)
}

#[test]
fn an_effect_that_is_off_isnt_moved_by_what_is_offered() {
    let page = kick().switched_off().page(&sets(), "Kick");
    let of_it: Vec<&str> = page
        .cells
        .iter()
        .filter(|cell| moved(cell).contains("1"))
        .map(|cell| cell.knob.name.as_str())
        .collect();
    assert!(of_it.is_empty(), "{of_it:?}");
}

#[test]
fn a_macro_says_when_everything_it_moves_is_off() {
    let sets = sets();
    let mut song = song()
        .folder("Kick")
        .track("Kick In")
        .effect("comp", &[("threshold", -20.0)])
        .track("Kick Out")
        .effect("comp", &[("threshold", -20.0)]);
    song.turn(&sets, "Kick", "Punch", 0.7);
    assert!(!song.cell(&sets, "Kick", "Punch").is_off);
    for (track, is_off) in [("Kick In", false), ("Kick Out", true)] {
        let action = ChainAction::BypassBlock {
            layer: MAIN.to_owned(),
            block: song.blocks(track, "comp")[0].clone(),
            bypass: true,
        };
        song.does(song.owner(track), action);
        assert_eq!(song.cell(&sets, "Kick", "Punch").is_off, is_off, "with {track} off");
    }
}

/// Also one that is never put in, only found (Even is a compressor's that is
/// there): switched off for a moment, its knob isn't somewhere else.
#[test]
fn a_macro_keeps_its_place_while_its_effect_is_off() {
    let sets = sets();
    for (origin, name, release) in [("punch", "Punch", 100.0), ("even", "Even", 300.0)] {
        let mut song = song().track("Kick").effect("comp", &[("attack", 2.0), ("release", release)]);
        song.turn(&sets, "Kick", name, 0.8);
        let on = place(&song.page(&sets, "Kick"), origin);
        let action = ChainAction::BypassBlock {
            layer: MAIN.to_owned(),
            block: "1".to_owned(),
            bypass: true,
        };
        song.does(song.owner("Kick"), action);
        let page = song.page(&sets, "Kick");
        assert_eq!(place(&page, origin), on, "{:?}", names(&page));
        assert!(page.cell(name).expect(name).is_off);
    }
}

#[test]
fn one_with_another_name_is_still_that_one() {
    let sets = sets();
    let mut song = kick();
    song.turn(&sets, "Kick", "Punch", 0.7);
    let before = song.page(&sets, "Kick");
    let rename = ChainAction::RenameMacro {
        name: "Punch".to_owned(),
        to: "Smack".to_owned(),
    };
    song.does(song.owner("Kick"), rename);
    let after = song.page(&sets, "Kick");
    assert_eq!(origins(&after), origins(&before));
    assert!(after.cell("Punch").is_none() && after.cell("Smack").is_some_and(|cell| cell.is_stored));
}

#[test]
fn one_taken_out_for_good_isnt_offered() {
    let sets = sets();
    let mut song = kick();
    let set = MacroSet {
        id: None,
        without: vec!["punch".to_owned(), format!("{}Weight", crate::REGION), crate::LOW_CUT.to_owned()],
    };
    song.does(song.owner("Kick"), ChainAction::SetMacroSet { set });
    let page = song.page(&sets, "Kick");
    assert_eq!(page.set, "kick", "its name still says so");
    for name in ["Punch", "Weight", "Low cut"] {
        assert!(page.cell(name).is_none(), "{name}");
    }
    assert!(page.cell("Drive").is_some() && page.cell("Knock").is_some());
}

#[test]
fn a_name_that_is_taken_gets_a_number() {
    let sets = sets();
    let mut song = kick();
    let own = Macro {
        name: "punch".to_owned(),
        origin: "somebody-elses".to_owned(),
        ..Macro::default()
    };
    song.does(song.owner("Kick"), ChainAction::PutMacro { knob: own, at: None });
    let page = song.page(&sets, "Kick");
    assert!(page.cell("punch").is_some_and(|cell| cell.is_stored) && page.cell("Punch").is_none());
    assert_eq!(page.cell("Punch 2").expect("offered").knob.origin, "punch");
    song.turn(&sets, "Kick", "Punch 2", 0.7);
    let page = song.page(&sets, "Kick");
    let of_it = page.cells.iter().filter(|cell| cell.knob.origin == "punch");
    assert_eq!(of_it.map(|cell| cell.knob.name.as_str()).collect::<Vec<_>>(), ["Punch 2"]);
}

/// Made by hand, from nothing: its name says what it is.
#[test]
fn one_made_by_hand_is_the_one_of_that_name() {
    let sets = sets();
    let mut song = kick();
    let own = Macro {
        name: "Punch".to_owned(),
        ..Macro::default()
    };
    song.does(song.owner("Kick"), ChainAction::PutMacro { knob: own, at: None });
    let page = song.page(&sets, "Kick");
    assert_eq!(page.cells.iter().filter(|cell| cell.knob.name.starts_with("Punch")).count(), 1);
    assert_eq!(place(&page, "punch"), None);
}

/// Turned down a long reverb is a short one, and a parallel compressor
/// turned up is hardly parallel: they stay their macro's.
#[test]
fn an_effect_a_macro_has_isnt_offered_to_another() {
    let sets = sets();
    let mut song = song()
        .track("Kick")
        .effect("comp", &[("mix", 0.6)])
        .effect("reverb", &[("mix", 0.2), ("decay", 0.4)]);
    song.turn(&sets, "Kick", "Thick", 1.0);
    song.turn(&sets, "Kick", "Reverb", 0.0);
    let page = song.page(&sets, "Kick");
    for name in ["Punch", "Room"] {
        let cell = page.cell(name).expect(name);
        assert!(cell.adds.is_some(), "{name} moves {:?}", moved(cell));
    }
}
