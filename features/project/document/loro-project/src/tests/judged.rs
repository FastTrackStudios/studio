//! What people decide while judging one kit's edit: each decision its own
//! record, so two people judging at once both keep theirs.

use editing::{Accepted, ClassLabel, DetectPatch, EditGroup, EditGroupId, EditingAction, Event, EventId, Preset, Refused, SpotKind};
use project::ProjectAction;

use super::super::{EDIT_EVENTS, EDIT_GROUPS, EDIT_JUDGED, EDIT_ZONES};
use crate::LoroProject;

const KIT: EditGroupId = EditGroupId(1);

fn kit(copy: &LoroProject) -> EditGroup {
    copy.state().editing.group(KIT).expect("the kit").clone()
}

fn gap(at: f64) -> Accepted {
    Accepted { kind: SpotKind::Gap, at }
}

fn accept(at: f64) -> ProjectAction {
    ProjectAction::Editing(EditingAction::AcceptPlaces {
        id: KIT,
        places: vec![gap(at)],
        again: false,
    })
}

fn quieter(class: &str) -> ProjectAction {
    ProjectAction::Editing(EditingAction::SetDetectSettings {
        id: KIT,
        patch: DetectPatch {
            sensitivity_db: Some(-3.0),
            ..DetectPatch::default()
        },
        classes: vec![ClassLabel::new(class)],
        reset: false,
    })
}

fn refused(class: &str, at: f64) -> Refused {
    Refused {
        take: Default::default(),
        class: ClassLabel::new(class),
        at,
    }
}

fn two_copies() -> (LoroProject, LoroProject) {
    let mut ours = LoroProject::new(1);
    let mut group = EditGroup::new(KIT, "Drums", Preset::plain());
    group.refused = vec![refused("Snare", 9.0), refused("Kick", 2.0)];
    ours.execute_all(&[ProjectAction::Editing(EditingAction::AddEditGroup { group })])
        .expect("the kit");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    (ours, theirs)
}

#[test]
fn two_people_judging_at_once_both_keep_what_they_decided() {
    let (mut ours, mut theirs) = two_copies();
    let mine = ours.execute_all(&[accept(4.0), quieter("Kick")]).expect("ours");
    let yours = theirs.execute_all(&[accept(1.0), quieter("Snare")]).expect("theirs");
    ours.import_all(&[yours]).expect("theirs, here");
    theirs.import_all(&[mine]).expect("ours, there");
    let merged = kit(&ours);
    assert_eq!(merged, kit(&theirs), "both copies the same");
    assert_eq!(merged.accepted, [gap(1.0), gap(4.0)]);
    assert_eq!(merged.class_detect.len(), 2);
    assert_eq!(merged.refused, [refused("Kick", 2.0), refused("Snare", 9.0)]);
}

#[test]
fn a_place_asked_about_again_leaves_the_list() {
    let (mut ours, mut theirs) = two_copies();
    ours.execute_all(&[accept(4.0), accept(6.0)]).expect("accepted");
    ours.execute_all(&[ProjectAction::Editing(EditingAction::AcceptPlaces {
        id: KIT,
        places: vec![gap(4.0)],
        again: true,
    })])
    .expect("again");
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    assert_eq!(kit(&theirs).accepted, [gap(6.0)]);
}

/// A song from before kept the whole list as one value in the kit's record:
/// read as it was, and the next decision moves it over with nothing lost.
#[test]
fn a_song_from_before_keeps_its_decisions() {
    let (ours, _) = two_copies();
    let record = ours
        .doc
        .get_map(EDIT_GROUPS)
        .get("1")
        .and_then(|value| value.into_container().ok()?.into_map().ok())
        .expect("the kit's record");
    let old = serde_json::to_value([gap(3.0)]).expect("a place serializes");
    record.insert("accepted", super::super::to_loro(&old)).expect("written");
    ours.doc.commit();
    let mut opened = LoroProject::new(5);
    opened.import_all(&[ours.snapshot()]).expect("the old song");
    assert_eq!(kit(&opened).accepted, [gap(3.0)]);
    opened.execute_all(&[accept(5.0)]).expect("accepted");
    let mut again = LoroProject::new(6);
    again.import_all(&[opened.snapshot()]).expect("the song, opened again");
    assert_eq!(kit(&again), kit(&opened));
    assert_eq!(kit(&again).accepted, [gap(3.0), gap(5.0)]);
    assert_eq!(kit(&again).refused.len(), 2, "what was in its own record is still there");
}

#[test]
fn a_hit_that_cant_be_read_costs_the_kit_nothing_else() {
    let (mut ours, _) = two_copies();
    for (id, at) in [("a", 1.0), ("b", 2.0)] {
        let event = Event::new(EventId::new(id), ClassLabel::new("Kick"), at);
        ours.execute_all(&[ProjectAction::Editing(EditingAction::AddEvent { id: KIT, event })])
            .expect("a hit");
    }
    ours.execute_all(&[accept(4.0)]).expect("judged");
    // What a later version might write, or a merge leave half of.
    for (map, key) in [(EDIT_EVENTS, "1/c"), (EDIT_ZONES, "1/1"), (EDIT_JUDGED, "1/accepted/gap@1")] {
        let record = ours.doc.get_map(map).insert_container(key, loro::LoroMap::new()).expect("a record");
        record.insert("at", "nowhere").expect("a field");
    }
    let groups = ours.doc.get_map(EDIT_GROUPS);
    let Some(loro::ValueOrContainer::Container(loro::Container::Map(group))) = groups.get("1") else {
        panic!("the kit's own record")
    };
    group.insert("detect", "loud ones").expect("a field");
    ours.doc.commit();
    let mut opened = LoroProject::new(3);
    opened.import_all(&[ours.snapshot()]).expect("the song");
    let kit = kit(&opened);
    assert_eq!(kit.events.iter().map(|event| event.at).collect::<Vec<_>>(), [1.0, 2.0]);
    assert_eq!((kit.name.as_str(), kit.accepted), ("Drums", vec![gap(4.0)]));
    assert!(kit.zones.is_empty());
}
