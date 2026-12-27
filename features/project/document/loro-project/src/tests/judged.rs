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

#[test]
fn saving_in_a_new_folder_keeps_the_playing_and_waiting_recordings() {
    use editing::passes::{Pass, Recording};
    use item::{Item, ItemAction, ItemId, KindData, KindValue};
    use track::{Track, TrackAction, TrackId};
    let mut doc = LoroProject::new(1);
    let audio = |source: &str| KindData::from([("source".into(), KindValue::Text(source.into()))]);
    let track = TrackId(1);
    let mut group = EditGroup::new(KIT, "Kit", Preset::plain());
    let mut actions = vec![
        TrackAction::AddTrack {
            track: Track::new(track, "Kick"),
        }
        .into(),
    ];
    let mut paths = Vec::new();
    for n in 1..=2 {
        let from = format!("Media/{n}.wav");
        let id = ItemId(n);
        let mut item = Item::new(id, track, "audio", 0., 2.);
        item.data = audio(&from);
        let mut event = Event::new(EventId::new(format!("kick{n}")), ClassLabel::new("Kick"), 1.);
        event.take.0 = from.clone();
        let mut gone = refused("Kick", 1.5);
        gone.take.0 = from;
        group.refused.push(gone);
        let mut waiting = vec![];
        if n == 1 {
            group.events.push(event);
        } else {
            waiting.push(event);
        }
        group.passes.push(Pass {
            ranges: vec![Recording::of(&item).unwrap()],
            settings: String::new(),
            complete: true,
            waiting: waiting.into(),
        });
        actions.push(ItemAction::AddItem { item }.into());
        paths.push(
            ItemAction::SetItemData {
                id,
                data: audio(&format!("/original/Media/{n}.wav")),
            }
            .into(),
        );
    }
    actions.push(EditingAction::AddEditGroup { group }.into());
    doc.execute_all(&actions).unwrap();
    doc.mend(&paths).unwrap();
    let mut read = LoroProject::new(2);
    read.import_all(&[doc.snapshot()]).unwrap();
    let group = kit(&read);
    assert_eq!(group.refused.len(), 2);
    assert_eq!(group.events[0].take.0, "/original/Media/1.wav");
    assert_eq!(group.passes[1].waiting[0].take.0, "/original/Media/2.wav");
    assert_eq!(group.passes[1].ranges[0].source, group.passes[1].waiting[0].take.0);
}
