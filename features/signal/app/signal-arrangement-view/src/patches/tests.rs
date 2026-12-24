use super::*;

fn section(name: &str, start: f64, end: f64) -> Section {
    Section {
        name: name.into(),
        colour: None,
        start,
        end,
    }
}

fn cue(section: &str, patch: &str) -> Cue {
    Cue {
        section: section.into(),
        patch: patch.into(),
        alternate: None,
    }
}

/// Intro 0–8, Verse 8–16, Chorus 16–24, Verse (2) 24–32, Chorus (2) 32–40.
fn song() -> Vec<Part> {
    parts(&[
        section("Verse", 8.0, 16.0),
        section("Intro", 0.0, 8.0),
        section("Chorus", 16.0, 24.0),
        section("Verse", 24.0, 32.0),
        section("Chorus", 32.0, 40.0),
        section("END", 40.0, 41.0),
    ])
}

fn sheet() -> Vec<Cue> {
    vec![
        cue("Intro", "Clean"),
        cue("Chorus", "Crunch"),
        cue("Verse (2)", "Clean"),
        cue("Chorus (2)", "Crunch"),
    ]
}

#[test]
fn parts_are_named_as_the_cue_sheet_was_made_end_dropped_repeats_numbered() {
    let names: Vec<_> = song().into_iter().map(|part| part.name).collect();
    assert_eq!(names, ["Intro", "Verse", "Chorus", "Verse (2)", "Chorus (2)"]);
}

#[test]
fn each_cue_is_an_item_over_its_part_named_by_its_patch() {
    let mut cues = sheet();
    cues.push(cue("Not in the song", "Lead"));
    let lane = lane(&cues, &song(), &|_| None);
    assert_eq!(lane.name, "Patch");
    let items: Vec<_> = lane
        .items
        .iter()
        .map(|item| (item.start, item.length, item.name.as_str()))
        .collect();
    assert_eq!(
        items,
        [
            (0.0, 8.0, "Clean"),
            (16.0, 8.0, "Crunch"),
            (24.0, 8.0, "Clean"),
            (32.0, 8.0, "Crunch")
        ]
    );
}

#[test]
fn a_click_plays_the_cue_in_force_there() {
    let (cues, parts) = (sheet(), song());
    assert_eq!(cue_at(&cues, &parts, 3.0), Some(0));
    assert_eq!(cue_at(&cues, &parts, 10.0), Some(0), "Verse has no cue: the Intro's still plays");
    assert_eq!(cue_at(&cues, &parts, 16.0), Some(1));
    assert_eq!(cue_at(&cues, &parts, 39.0), Some(3));
    assert_eq!(cue_at(&[], &parts, 3.0), None);
    assert_eq!(
        cue_at(&[cue("Chorus", "Crunch")], &parts, 3.0),
        Some(0),
        "before the first: the first"
    );
}

#[test]
fn adding_puts_the_change_in_time_order_and_refuses_a_part_with_one() {
    let (cues, parts) = (sheet(), song());
    let added = add(&cues, &parts, 1, "Drive").expect("Verse has none");
    assert_eq!(added[1], cue("Verse", "Drive"));
    assert_eq!(added.len(), 5);
    assert_eq!(add(&cues, &parts, 2, "Drive"), None, "Chorus has one");
    assert_eq!(add(&cues, &parts, 9, "Drive"), None, "no such part");
    assert_eq!(add(&cues, &parts, 1, " "), None, "no patch");
    assert_eq!(add(&[], &parts, 3, "Lead"), Some(vec![cue("Verse (2)", "Lead")]));
}

#[test]
fn deleting_takes_the_one_change_out() {
    let cues = sheet();
    assert_eq!(
        delete(&cues, 1),
        Some(vec![cue("Intro", "Clean"), cue("Verse (2)", "Clean"), cue("Chorus (2)", "Crunch")])
    );
    assert_eq!(delete(&cues, 4), None);
}

#[test]
fn moving_keeps_the_patch_and_the_order() {
    let (cues, parts) = (sheet(), song());
    let moved = move_to(&cues, &parts, 1, 1).expect("Chorus to Verse");
    assert_eq!(
        moved,
        [
            cue("Intro", "Clean"),
            cue("Verse", "Crunch"),
            cue("Verse (2)", "Clean"),
            cue("Chorus (2)", "Crunch")
        ]
    );
    let later = move_to(&cues, &parts, 0, 1).expect("Intro to Verse");
    assert_eq!(later[0], cue("Verse", "Clean"));
    assert_eq!(move_to(&cues, &parts, 1, 3), None, "Verse (2) has its own");
    assert_eq!(move_to(&cues, &parts, 1, 2), None, "where it is already");
    assert_eq!(move_to(&cues, &parts, 7, 1), None);
}

#[test]
fn another_patch_changes_only_that_cue() {
    let cues = sheet();
    let changed = set_patch(&cues, 2, "Lead").expect("a change");
    assert_eq!(changed[2], cue("Verse (2)", "Lead"));
    assert_eq!(changed[3], cues[3]);
    assert_eq!(set_patch(&cues, 2, "Clean"), None);
    assert_eq!(set_patch(&cues, 9, "Lead"), None);
}

#[test]
fn the_patches_offered_are_the_profiles_then_the_sheets() {
    let known = vec!["Clean".to_owned(), "Lead".to_owned()];
    assert_eq!(offered(&known, &sheet()), ["Clean", "Lead", "Crunch"]);
}

/// `cues` with `edits` applied as the host applies them.
fn applied(cues: &[Cue], edits: &[CueEdit]) -> Vec<Cue> {
    let mut sheet = signal_cues::CueSheet::default();
    sheet.songs.insert("Song".into(), cues.to_vec());
    for edit in edits {
        signal_cues::apply(&mut sheet, "Song", edit).expect("the host takes it");
    }
    sheet.cues("Song").to_vec()
}

#[test]
fn each_gesture_is_the_cue_edits_that_make_its_sheet() {
    let (cues, parts) = (sheet(), song());
    let made = |gesture: Gesture| applied(&cues, &edits(&cues, &parts, &gesture).expect("taken"));
    assert_eq!(
        made(Gesture::Add {
            part: 1,
            patch: "Drive".into()
        }),
        add(&cues, &parts, 1, "Drive").expect("added")
    );
    assert_eq!(
        made(Gesture::Patch {
            cue: 2,
            patch: "Lead".into()
        }),
        set_patch(&cues, 2, "Lead").expect("changed")
    );
    assert_eq!(made(Gesture::Delete { cue: 1 }), delete(&cues, 1).expect("deleted"));
    assert_eq!(
        made(Gesture::Move { cue: 1, part: 1 }),
        move_to(&cues, &parts, 1, 1).expect("moved back")
    );
    assert_eq!(
        made(Gesture::Move { cue: 0, part: 1 }),
        move_to(&cues, &parts, 0, 1).expect("moved on")
    );
    assert_eq!(
        edits(
            &cues,
            &parts,
            &Gesture::Add {
                part: 2,
                patch: "Drive".into()
            }
        ),
        None,
        "Chorus has one"
    );
    assert_eq!(edits(&cues, &parts, &Gesture::Move { cue: 1, part: 3 }), None, "Verse (2) has one");
}
