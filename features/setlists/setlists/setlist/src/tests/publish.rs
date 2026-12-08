//! Publishing: each publish is the next revision, kept as it was sent;
//! anything changed after it is unpublished. Invented names.

use people::{Person, PersonKey};

use super::*;

fn run(state: &Setlists, action: SetlistAction) -> Setlists {
    state.apply(&action, &library()).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn publish(note: &str) -> SetlistAction {
    SetlistAction::PublishSetlist {
        setlist: id("sunday"),
        note: note.into(),
        by: Some(PersonKey::new("tess-vale")),
        date: Some(Date {
            year: 2027,
            month: 3,
            day: 7,
        }),
    }
}

fn with_tess() -> Setlists {
    run(
        &sunday(),
        SetlistAction::PutPerson {
            person: Person::named("tess-vale", "Tess Vale"),
        },
    )
}

#[test]
fn publishing_keeps_each_revision_as_it_was_sent() {
    let state = with_tess();
    assert!(state.unpublished(&id("sunday")), "never published");
    assert_eq!(
        state.revision(&id("sunday"), None),
        Err(SetlistError::NotPublished { setlist: id("sunday") })
    );

    let first = run(&state, publish("First draft"));
    let sent = first.revision(&id("sunday"), None).unwrap();
    assert_eq!(
        sent.details.published,
        Some(Published {
            revision: 1,
            date: Some(Date {
                year: 2027,
                month: 3,
                day: 7
            }),
            by: Some(PersonKey::new("tess-vale")),
            note: "First draft".into(),
        })
    );
    assert_eq!(first.get(&id("sunday")), Some(sent), "the setlist carries its last publish");
    assert!(!first.unpublished(&id("sunday")));

    let moved = run(
        &first,
        SetlistAction::MoveEntry {
            setlist: id("sunday"),
            entry: EntryId(3),
            to: 0,
        },
    );
    assert!(moved.unpublished(&id("sunday")), "a change after a publish is unpublished");
    assert_eq!(moved.revision(&id("sunday"), Some(1)).unwrap().entries.len(), 3);
    assert_eq!(
        moved.revision(&id("sunday"), Some(1)).unwrap().entries[0].id,
        EntryId(1),
        "revision 1 is as it was sent"
    );

    let second = run(&moved, publish("Closer first"));
    assert_eq!(second.revisions(&id("sunday")).len(), 2);
    assert_eq!(
        second
            .revision(&id("sunday"), None)
            .unwrap()
            .details
            .published
            .as_ref()
            .map(|p| p.revision),
        Some(2)
    );
    assert_eq!(second.revision(&id("sunday"), None).unwrap().entries[0].id, EntryId(3));
}

#[test]
fn publishing_is_refused_with_nothing_new_an_unknown_person_or_a_bad_date() {
    let state = run(&with_tess(), publish("First draft"));
    assert_eq!(
        refused(&state, publish("Again")),
        SetlistError::NothingToPublish { setlist: id("sunday") }
    );
    assert_eq!(
        refused(
            &with_tess(),
            SetlistAction::PublishSetlist {
                setlist: id("sunday"),
                note: String::new(),
                by: Some(PersonKey::new("nobody")),
                date: None,
            }
        ),
        SetlistError::People(people::PeopleError::NoSuchPerson {
            person: PersonKey::new("nobody")
        })
    );
    let bad = Date {
        year: 2027,
        month: 2,
        day: 30,
    };
    assert_eq!(
        refused(
            &with_tess(),
            SetlistAction::PublishSetlist {
                setlist: id("sunday"),
                note: String::new(),
                by: None,
                date: Some(bad),
            }
        ),
        SetlistError::NotADate { date: bad }
    );
    assert_eq!(
        refused(
            &with_tess(),
            SetlistAction::PublishSetlist {
                setlist: id("monday"),
                note: String::new(),
                by: None,
                date: None,
            }
        ),
        SetlistError::NoSuchSetlist { setlist: id("monday") }
    );
    assert_eq!(
        state.revision(&id("sunday"), Some(4)),
        Err(SetlistError::NoSuchRevision {
            setlist: id("sunday"),
            revision: 4
        })
    );
}

#[test]
fn only_publishing_sets_the_publish_and_a_copy_or_a_delete_drops_it() {
    let state = run(&with_tess(), publish("First draft"));
    let stamp = state.get(&id("sunday")).unwrap().details.published.clone();
    let details = Details {
        notes: "Warm up at 9".into(),
        published: None,
        ..Details::default()
    };
    let set = run(
        &state,
        SetlistAction::SetDetails {
            setlist: id("sunday"),
            details,
        },
    );
    assert_eq!(
        set.get(&id("sunday")).unwrap().details.published,
        stamp,
        "setting details keeps the last publish"
    );

    let copied = run(
        &state,
        SetlistAction::DuplicateSetlist {
            setlist: id("sunday"),
            id: id("sunday-2"),
            name: "Sunday 2".into(),
        },
    );
    assert_eq!(copied.get(&id("sunday-2")).unwrap().details.published, None);
    assert!(copied.revisions(&id("sunday-2")).is_empty());

    let made = run(
        &state,
        SetlistAction::CreateSetlist {
            id: id("made"),
            name: "Made".into(),
            details: Details {
                published: stamp,
                ..Details::default()
            },
        },
    );
    assert_eq!(
        made.get(&id("made")).unwrap().details.published,
        None,
        "a new setlist isn't published"
    );

    let gone = run(&state, SetlistAction::DeleteSetlist { setlist: id("sunday") });
    assert!(gone.revisions(&id("sunday")).is_empty());
}

#[test]
fn revisions_are_read_back_in_order_and_strays_are_left_out() {
    let state = sunday();
    let mut one = state.get(&id("sunday")).unwrap().clone();
    let stamp = |revision| {
        Some(Published {
            revision,
            date: None,
            by: None,
            note: String::new(),
        })
    };
    one.details.published = stamp(2);
    let mut two = one.clone();
    two.details.published = stamp(1);
    let mut stray = one.clone();
    stray.id = id("gone");
    let mut unstamped = one.clone();
    unstamped.details.published = None;
    let read = state.with_revisions([one, two, stray, unstamped]);
    let order: Vec<_> = read
        .revisions(&id("sunday"))
        .iter()
        .map(|one| one.details.published.as_ref().unwrap().revision)
        .collect();
    assert_eq!(order, [1, 2]);
    assert!(read.revisions(&id("gone")).is_empty());
}
