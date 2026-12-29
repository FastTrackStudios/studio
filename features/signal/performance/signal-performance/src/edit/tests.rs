use alloc::{string::ToString, vec::Vec};

use super::*;
use crate::worship_guitar;

fn rig() -> Profile {
    worship_guitar("/captures")
}

fn sid(id: &str) -> StackId {
    StackId(id.into())
}

fn pid(id: &str) -> PatchId {
    PatchId(id.into())
}

/// The profile after `edit`, which must be done and leave it valid.
fn after(profile: &Profile, edit: ProfileEdit) -> (Profile, Edited) {
    let mut next = profile.clone();
    let made = next.edit(edit).expect("done");
    next.validate().expect("still valid");
    (next, made)
}

/// `edit` refused with `why`, the profile untouched.
fn refused(profile: &Profile, edit: ProfileEdit, why: EditError) {
    let mut next = profile.clone();
    assert_eq!(next.edit(edit), Err(why));
    assert_eq!(&next, profile, "a refused edit changes nothing");
}

fn first(profile: &Profile) -> (StackId, PatchId) {
    let s = &profile.stacks[0];
    (s.id.clone(), s.patches[0].id.clone())
}

fn names(stack: &Stack) -> Vec<&str> {
    stack.patches.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn the_profile_is_renamed_and_an_empty_name_refused() {
    let p = rig();
    let (next, _) = after(&p, ProfileEdit::RenameProfile { name: "  Sunday  ".into() });
    assert_eq!(next.name, "Sunday");
    refused(&p, ProfileEdit::RenameProfile { name: " ".into() }, EditError::NoName);
}

#[test]
fn a_new_stack_comes_last_with_one_empty_patch_and_a_taken_name_is_refused() {
    let p = rig();
    let (next, made) = after(
        &p,
        ProfileEdit::NewStack {
            name: "Swell Pads".into(),
            colour: "#123456".into(),
            from: PatchFrom::Empty,
        },
    );
    let stack = next.stacks.last().expect("a stack");
    assert_eq!(
        (stack.id.0.as_str(), stack.name.as_str(), stack.colour.as_str()),
        ("swell-pads", "Swell Pads", "#123456")
    );
    assert_eq!(names(stack), ["Swell Pads"]);
    assert!(
        stack.patches[0].chain.lanes.iter().all(|lane| lane.blocks.is_empty()),
        "nothing in it"
    );
    assert_eq!(
        made,
        Edited {
            stack: Some(sid("swell-pads")),
            patch: Some(stack.patches[0].id.clone()),
            block: None
        }
    );
    let taken = p.stacks[0].name.to_uppercase();
    refused(
        &p,
        ProfileEdit::NewStack {
            name: taken.clone(),
            colour: "#000000".into(),
            from: PatchFrom::Empty,
        },
        EditError::Taken(taken),
    );
}

#[test]
fn a_new_stack_can_start_with_a_patch_given_from_another_profile() {
    let p = rig();
    let from = signal_performance_given();
    let (next, made) = after(
        &p,
        ProfileEdit::NewStack {
            name: "Bass".into(),
            colour: "#000000".into(),
            from: PatchFrom::Given(from.clone()),
        },
    );
    let stack = next.stacks.last().expect("a stack");
    assert_eq!(
        (stack.patches.len(), &stack.patches[0].name, &stack.patches[0].chain),
        (1, &from.name, &from.chain)
    );
    assert_eq!(made.patch, Some(stack.patches[0].id.clone()));
    let text = r##"{"edit": "new_stack", "name": "X", "colour": "#000"}"##;
    assert!(
        matches!(
            serde_json::from_str::<ProfileEdit>(text),
            Ok(ProfileEdit::NewStack {
                from: PatchFrom::Empty,
                ..
            })
        ),
        "an empty patch unless said"
    );
}

fn signal_performance_given() -> Patch {
    crate::worship_bass("/c").stacks[0].patches[0].clone()
}

#[test]
fn a_stack_is_renamed_unless_another_has_the_name() {
    let p = rig();
    let (a, _) = first(&p);
    let (next, _) = after(
        &p,
        ProfileEdit::RenameStack {
            stack: a.clone(),
            name: "Glass".into(),
        },
    );
    assert_eq!(next.stacks[0].name, "Glass");
    let other = p.stacks[1].name.clone();
    refused(
        &p,
        ProfileEdit::RenameStack {
            stack: a,
            name: other.clone(),
        },
        EditError::Taken(other),
    );
    refused(
        &p,
        ProfileEdit::RenameStack {
            stack: sid("nowhere"),
            name: "X".into(),
        },
        EditError::NoStack(sid("nowhere")),
    );
}

#[test]
fn deleting_a_stack_empties_its_switches_and_moves_the_playing_patch_but_never_the_last() {
    let p = rig();
    let playing = p.playing.stack.clone();
    let (next, _) = after(&p, ProfileEdit::DeleteStack { stack: playing.clone() });
    assert!(next.stacks.iter().all(|s| s.id != playing));
    assert!(
        next.switches
            .main
            .iter()
            .chain(&next.switches.hold)
            .all(|s| !matches!(s, Switch::Stack(id) if *id == playing))
    );
    assert_eq!(next.playing.stack, next.stacks[0].id, "the first stack's opening patch plays");
    let mut one = p.clone();
    one.stacks.truncate(1);
    one.playing = opening(&one.stacks[0]);
    one.switches.main = Default::default();
    one.switches.hold = Default::default();
    let only = one.stacks[0].id.clone();
    refused(&one, ProfileEdit::DeleteStack { stack: only }, EditError::LastStack);
}

#[test]
fn a_stack_moves_to_its_place_the_others_in_order() {
    let p = rig();
    let order = |p: &Profile| p.stacks.iter().map(|s| s.id.0.clone()).collect::<Vec<_>>();
    let mut want = order(&p);
    let moved = want.remove(0);
    want.insert(2, moved.clone());
    let (next, _) = after(
        &p,
        ProfileEdit::MoveStack {
            stack: StackId(moved.clone()),
            to: 2,
        },
    );
    assert_eq!(order(&next), want);
    let (last, _) = after(
        &p,
        ProfileEdit::MoveStack {
            stack: StackId(moved.clone()),
            to: 99,
        },
    );
    assert_eq!(order(&last).last(), Some(&moved), "past the end: last");
}

#[test]
fn a_new_patch_is_empty_a_copy_or_one_given_and_its_name_unique_in_its_stack() {
    let p = rig();
    let (a, first_patch) = first(&p);
    let (empty, made) = after(
        &p,
        ProfileEdit::NewPatch {
            stack: a.clone(),
            name: "Blank".into(),
            from: PatchFrom::Empty,
        },
    );
    let blank = empty.stacks[0].patches.last().expect("added");
    assert_eq!((blank.name.as_str(), Some(blank.id.clone())), ("Blank", made.patch));
    let (copied, made) = after(
        &p,
        ProfileEdit::NewPatch {
            stack: a.clone(),
            name: "Copy".into(),
            from: PatchFrom::Copy {
                stack: a.clone(),
                patch: first_patch.clone(),
            },
        },
    );
    let copy = copied.stacks[0].patches.last().expect("added");
    assert_eq!(copy.chain.lanes, p.stacks[0].patches[0].chain.lanes, "the same sound");
    assert_ne!(Some(copy.id.clone()), Some(first_patch.clone()), "its own id");
    assert_eq!(made.patch, Some(copy.id.clone()));
    let given = p.stacks[1].patches[0].clone();
    let (taken_in, _) = after(
        &p,
        ProfileEdit::NewPatch {
            stack: a.clone(),
            name: "Given".into(),
            from: PatchFrom::Given(given),
        },
    );
    assert_eq!(taken_in.stacks[0].patches.last().map(|q| q.name.as_str()), Some("Given"));
    let name = p.stacks[0].patches[0].name.clone();
    refused(
        &p,
        ProfileEdit::NewPatch {
            stack: a.clone(),
            name: name.clone(),
            from: PatchFrom::Empty,
        },
        EditError::Taken(name),
    );
    refused(
        &p,
        ProfileEdit::NewPatch {
            stack: a.clone(),
            name: "X".into(),
            from: PatchFrom::Copy {
                stack: a,
                patch: pid("nowhere"),
            },
        },
        EditError::NoPatch {
            stack: p.stacks[0].id.clone(),
            patch: pid("nowhere"),
        },
    );
}

#[test]
fn a_patch_is_renamed_unless_its_stack_has_the_name() {
    let p = rig();
    let s = &p.stacks[0];
    assert!(s.patches.len() > 1, "the fixture's first stack has two patches");
    let (next, _) = after(
        &p,
        ProfileEdit::RenamePatch {
            stack: s.id.clone(),
            patch: s.patches[0].id.clone(),
            name: "Shimmer Clean".into(),
        },
    );
    assert_eq!(next.stacks[0].patches[0].name, "Shimmer Clean");
    let other = s.patches[1].name.clone();
    refused(
        &p,
        ProfileEdit::RenamePatch {
            stack: s.id.clone(),
            patch: s.patches[0].id.clone(),
            name: other.clone(),
        },
        EditError::Taken(other),
    );
}

#[test]
fn deleting_a_patch_keeps_the_opening_one_and_the_playing_one_valid_but_never_the_last() {
    let p = rig();
    let s = &p.stacks[0];
    let (next, _) = after(
        &p,
        ProfileEdit::DeletePatch {
            stack: s.id.clone(),
            patch: s.patches[0].id.clone(),
        },
    );
    assert_eq!(next.stacks[0].patches.len(), s.patches.len() - 1);
    assert!(next.stacks[0].playing_patch < next.stacks[0].patches.len());
    let mut lone = p.clone();
    lone.stacks[0].patches.truncate(1);
    lone.stacks[0].playing_patch = 0;
    lone.playing = opening(&lone.stacks[0]);
    let only = lone.stacks[0].patches[0].id.clone();
    refused(
        &lone,
        ProfileEdit::DeletePatch {
            stack: lone.stacks[0].id.clone(),
            patch: only,
        },
        EditError::LastPatch,
    );
}

#[test]
fn a_patch_moves_within_its_stack_or_to_another_and_a_copy_is_named_afresh() {
    let p = rig();
    let (a, b) = (p.stacks[0].id.clone(), p.stacks[1].id.clone());
    let moving = p.stacks[0].patches[0].clone();
    let (within, _) = after(
        &p,
        ProfileEdit::MovePatch {
            stack: a.clone(),
            patch: moving.id.clone(),
            into: a.clone(),
            to: 9,
            copy: false,
        },
    );
    assert_eq!(within.stacks[0].patches.last().map(|q| &q.id), Some(&moving.id));
    // A stack last on a patch that's gone (deleted in another window).
    let mut past = p.clone();
    past.stacks[0].playing_patch = past.stacks[0].patches.len();
    let (within, _) = after(
        &past,
        ProfileEdit::MovePatch {
            stack: a.clone(),
            patch: moving.id.clone(),
            into: a.clone(),
            to: 9,
            copy: false,
        },
    );
    assert_eq!(within.stacks[0].playing_patch, 0);
    let (across, made) = after(
        &p,
        ProfileEdit::MovePatch {
            stack: a.clone(),
            patch: moving.id.clone(),
            into: b.clone(),
            to: 0,
            copy: false,
        },
    );
    assert_eq!(across.stacks[1].patches[0].name, moving.name);
    assert!(across.stacks[0].patches.iter().all(|q| q.name != moving.name), "moved, not copied");
    assert_eq!(made.stack, Some(b.clone()));
    let (copied, _) = after(
        &p,
        ProfileEdit::MovePatch {
            stack: a.clone(),
            patch: moving.id.clone(),
            into: a.clone(),
            to: 1,
            copy: true,
        },
    );
    assert_eq!(
        copied.stacks[0].patches[1].name,
        free_name(&moving.name, &names(&p.stacks[0])),
        "a duplicate beside it, named afresh"
    );
    assert_eq!(copied.stacks[0].patches.len(), p.stacks[0].patches.len() + 1);
}

#[test]
fn moving_the_playing_patch_away_keeps_it_playing() {
    let mut p = rig();
    let (a, b) = (p.stacks[0].id.clone(), p.stacks[1].id.clone());
    let moving = p.stacks[0].patches[0].id.clone();
    p.playing = Playing {
        stack: a.clone(),
        patch: moving.clone(),
    };
    let (next, made) = after(
        &p,
        ProfileEdit::MovePatch {
            stack: a,
            patch: moving,
            into: b.clone(),
            to: 0,
            copy: false,
        },
    );
    assert_eq!(
        next.playing,
        Playing {
            stack: b,
            patch: made.patch.expect("its id")
        }
    );
}

#[test]
fn the_patch_a_stack_opens_on_is_chosen() {
    let p = rig();
    let s = &p.stacks[0];
    let (next, _) = after(
        &p,
        ProfileEdit::OpensOn {
            stack: s.id.clone(),
            patch: s.patches[1].id.clone(),
        },
    );
    assert_eq!(next.stacks[0].playing_patch, 1);
    refused(
        &p,
        ProfileEdit::OpensOn {
            stack: s.id.clone(),
            patch: pid("nowhere"),
        },
        EditError::NoPatch {
            stack: s.id.clone(),
            patch: pid("nowhere"),
        },
    );
}

#[test]
fn a_free_name_counts_up_from_two_and_an_id_from_its_name() {
    assert_eq!(free_name("Clean", &["Lead"]), "Clean");
    assert_eq!(free_name("Clean", &["clean", "Clean 2"]), "Clean 3");
    assert_eq!(slug("Big  Lead · Verb"), "big-lead-verb");
    assert_eq!(free_id("lead", &["lead", "lead-2"]), "lead-3");
    assert_eq!(slug("··"), "untitled".to_string());
}

#[test]
fn an_edit_reads_and_writes_as_json() {
    let edit = ProfileEdit::MovePatch {
        stack: sid("clean"),
        patch: pid("verb"),
        into: sid("lead"),
        to: 0,
        copy: true,
    };
    let text = serde_json::to_string(&edit).expect("written");
    assert!(text.contains("\"edit\":\"move_patch\""), "{text}");
    assert_eq!(serde_json::from_str::<ProfileEdit>(&text).expect("read"), edit);
}

#[test]
fn a_stack_duplicated_comes_just_after_it_with_every_patch_and_a_name_of_its_own() {
    let p = rig();
    let from = p.stacks[0].clone();
    let (next, made) = after(
        &p,
        ProfileEdit::DuplicateStack {
            stack: from.id.clone(),
            name: "Clean Two".into(),
        },
    );
    let copy = &next.stacks[1];
    assert_eq!((copy.name.as_str(), copy.id.0.as_str()), ("Clean Two", "clean-two"));
    assert_eq!(names(copy), names(&from), "every patch");
    assert_eq!(copy.colour, from.colour);
    assert_eq!(next.stacks.len(), p.stacks.len() + 1);
    assert_eq!(made.stack, Some(sid("clean-two")));
    refused(
        &p,
        ProfileEdit::DuplicateStack {
            stack: from.id.clone(),
            name: from.name.to_lowercase(),
        },
        EditError::Taken(from.name.to_lowercase()),
    );
    refused(
        &p,
        ProfileEdit::DuplicateStack {
            stack: sid("nope"),
            name: "X".into(),
        },
        EditError::NoStack(sid("nope")),
    );
}

#[test]
fn a_blocks_edit_names_the_block_and_a_refused_one_changes_nothing() {
    use crate::blocks::{BlockEdit, BlockError};
    let mut profile = crate::worship_guitar("/c");
    let (stack, patch) = (profile.playing.stack.clone(), profile.playing.patch.clone());
    let edit = |change| ProfileEdit::Blocks {
        stack: stack.clone(),
        patch: patch.clone(),
        change,
    };
    let made = profile.edit(edit(BlockEdit::Stack { block: "delay".into() })).expect("copied");
    let copy = made.block.expect("the copy");
    assert_eq!((made.stack, made.patch), (Some(stack.clone()), Some(patch.clone())));
    assert!(profile.blocks().iter().any(|block| block.id == copy) && copy != "delay");
    profile.validate().expect("valid");
    let before = profile.clone();
    let refused = profile.edit(edit(BlockEdit::Delete { block: "gone".into() }));
    assert_eq!(refused, Err(EditError::Block(BlockError::NoBlock("gone".into()))));
    assert_eq!(profile, before);
    let words = serde_json::to_string(&edit(BlockEdit::Delete { block: "delay".into() })).expect("written");
    assert_eq!(
        serde_json::from_str::<ProfileEdit>(&words).expect("read"),
        edit(BlockEdit::Delete { block: "delay".into() }),
        "{words}"
    );
}
