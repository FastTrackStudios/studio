use item::{ItemAction, ItemError, ItemId};
use project::{HistoryAction, ProjectAction, ProjectError};
use timeline::TimelineAction;
use timeline_view_model::{Edit, Refusal};
use transport::TransportAction;

use super::*;

#[test]
fn every_named_fixture_builds() {
    for name in NAMES {
        let fixture = named(name).expect("listed, so named");
        assert_eq!(fixture.name, name);
    }
    assert!(named("nothing-by-that-name").is_none());
}

#[test]
fn the_song_has_what_its_doc_says() {
    let song = song();
    let project = &song.project;
    assert_eq!(project.tracks.len(), 12);
    for id in [song::DRUMS, song::KICK, song::SNARE, song::OVERHEADS] {
        assert_eq!(project.mixer.look(id).color, Some(0xef4444));
    }
    assert_eq!(project.mixer.look(song::BASS).color, Some(0xfacc15));
    assert_eq!(
        project.tracks.get(song::KICK).and_then(|track| track.parent),
        Some(song::DRUMS),
        "the kick is in the drums folder"
    );
    for id in [song::GUITARS, song::GUITAR_L, song::GUITAR_R] {
        assert_eq!(project.mixer.look(id).color, Some(0x3b82f6));
    }
    assert_eq!(project.mixer.look(song::KEYS).color, Some(0x22c55e));
    assert_eq!(project.marks.regions().len(), song::SECTIONS.len());
    assert_eq!(project.marks.markers().len(), 2);
    assert_eq!(project.tempo.tempo_at(time::Seconds(76.0)), 100.0, "a tempo change into the outro");
    let vocal = project.comping(Owner::Track(song::VOCAL));
    assert_eq!(vocal.lanes().len(), 2);
    assert_eq!(vocal.comp(song::COMP).map(|comp| comp.areas.len()), Some(2));
    assert_eq!(song.timeline.presence.items, [song::BASS_INTRO]);
    assert!(project.items.all().len() > 40);
}

#[test]
fn stress_has_hundreds_of_tracks_and_thousands_of_items() {
    let stress = named("stress").expect("listed");
    assert_eq!(stress.project.tracks.len() as u64, STRESS_TRACKS);
    assert_eq!(stress.project.items.all().len() as u64, STRESS_TRACKS * STRESS_ITEMS_PER_TRACK);
}

fn moved(id: ItemId, position: f64) -> Edit {
    Edit::Project(
        ItemAction::MoveItem {
            id,
            track: one::TRACK,
            position,
        }
        .into(),
    )
}

#[test]
fn a_project_edit_changes_the_project_and_is_undone_and_redone() {
    let mut desk = Desk::new(one_track());
    desk.execute(moved(one::ITEM, 3.0), 0).expect("moves");
    assert_eq!(desk.project().items.get(one::ITEM).map(|item| item.position), Some(3.0));
    desk.execute(Edit::Project(ProjectAction::History(HistoryAction::Undo)), 0)
        .expect("undoes");
    assert_eq!(desk.project().items.get(one::ITEM).map(|item| item.position), Some(1.0));
    desk.execute(Edit::Project(ProjectAction::History(HistoryAction::Redo)), 0)
        .expect("redoes");
    assert_eq!(desk.project().items.get(one::ITEM).map(|item| item.position), Some(3.0));
}

#[test]
fn undo_with_nothing_done_is_refused() {
    let mut desk = Desk::new(one_track());
    let refused = desk.execute(Edit::Project(ProjectAction::History(HistoryAction::Undo)), 0);
    assert!(matches!(
        refused,
        Err(Refusal::Project(ProjectError::Project(project::ProjectRefusal::NothingToUndo)))
    ));
}

#[test]
fn a_refused_edit_changes_nothing_and_is_kept_with_its_reason() {
    let mut desk = Desk::new(one_track());
    let before = desk.project().clone();
    let refused = desk.execute(moved(ItemId(99), 3.0), 0);
    assert!(
        matches!(refused, Err(Refusal::Project(ProjectError::Item(ItemError::NoSuchItem { .. })))),
        "{refused:?}"
    );
    assert_eq!(desk.project(), &before);
    assert_eq!(desk.undoable(), 0);
    assert_eq!(desk.sent().len(), 1);
    assert!(desk.sent()[0].refused.is_some());
}

#[test]
fn a_timeline_edit_is_not_an_undo_step() {
    let mut desk = Desk::new(one_track());
    desk.execute(TimelineAction::SetEditCursor { at: 2.0 }.into(), 0).expect("sets");
    assert_eq!(desk.timeline().presence.edit_cursor, 2.0);
    assert_eq!(desk.undoable(), 0);
}

#[test]
fn removing_a_selected_item_drops_it_from_the_selection() {
    let mut desk = Desk::new(song());
    desk.execute(Edit::Project(ItemAction::RemoveItem { id: song::BASS_INTRO }.into()), 0)
        .expect("removes");
    assert!(desk.timeline().presence.items.is_empty());
}

#[test]
fn a_seek_moves_the_playhead_and_playing_moves_it_on() {
    let mut desk = Desk::new(one_track());
    desk.execute(TransportAction::Seek { seconds: 2.0 }.into(), 0).expect("seeks");
    assert_eq!(desk.playhead(0), 2.0);
    desk.execute(TransportAction::Play.into(), 0).expect("plays");
    assert_eq!(desk.playhead(48_000), 3.0, "a second of frames later");
}

#[test]
fn several_actions_are_one_step() {
    let mut desk = Desk::new(one_track());
    desk.execute_all(vec![
        ItemAction::MoveItem {
            id: one::ITEM,
            track: one::TRACK,
            position: 2.0,
        }
        .into(),
        ItemAction::MoveItem {
            id: one::ITEM,
            track: one::TRACK,
            position: 6.0,
        }
        .into(),
    ])
    .expect("both move");
    assert_eq!(desk.undoable(), 1);
}

#[test]
fn midi_has_a_chord_a_bar_under_a_melody_in_e_flat() {
    let fixture = named("midi").expect("listed");
    let item = fixture.project.items.get(midi::ids::ITEM).expect("the item");
    let content = midi_item::MidiItem::of(item).expect("a MIDI item");
    assert_eq!(content.notes.len(), 26, "four chords of three, a melody of fourteen");
    assert_eq!(content.notes[&midi::ids::EB_ROOT].pitch, 51);
    assert_eq!(
        content.notes[&midi::ids::C_SHARP].spelling.map(|s| s.to_string()),
        Some("C#".into())
    );
    assert!(
        content
            .events
            .values()
            .any(|event| matches!(event.body, midi_item::Body::Key { sharps: -3, minor: false }))
    );
    assert_eq!(fixture.timeline.presence.items, [midi::ids::ITEM], "opened on it");
}
