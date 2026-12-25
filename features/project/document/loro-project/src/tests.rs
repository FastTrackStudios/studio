mod chart_document;
mod judged;
mod midi_ports;
mod old_session_sync;
mod reference;
mod two_people;

use super::*;

/// Reading the document out (to save it, to send it, to look at how it
/// was) is no edit: the step before is still there to take back.
#[test]
fn undo_outlives_every_way_of_reading_the_document() {
    type Read = fn(&LoroProject, &[u8]);
    let reads: [(&str, Read); 6] = [
        ("snapshot", |p, _| drop(p.snapshot())),
        ("shallow snapshot", |p, _| drop(p.shallow_snapshot())),
        ("missing from", |p, v| drop(p.missing_from(v))),
        ("updates since", |p, v| drop(p.updates_since(v))),
        ("state at", |p, v| assert!(p.state_at(v).is_some())),
        ("state", |p, _| drop(p.state())),
    ];
    let mut lost = Vec::new();
    for (name, read) in reads {
        let mut project = LoroProject::new(1);
        let add = |id: u64| {
            ProjectAction::from(track::TrackAction::AddTrack {
                track: Track::new(TrackId(id), "t"),
            })
        };
        project.execute_all(&[add(1)]).unwrap();
        let version = project.version();
        project.execute_all(&[add(2)]).unwrap();
        read(&project, &version);
        if project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).is_err() {
            lost.push(name);
        }
    }
    assert!(lost.is_empty(), "the undo stack was emptied by: {lost:?}");
}

/// Taking back an edit of the safety rules made before a panic, or doing it
/// again after, neither ends the panic nor brings it back.
#[test]
fn undo_of_a_safety_rule_leaves_the_panic_as_it_is() {
    use light_safety::SafetyAction as S;
    let mut project = LoroProject::new(1);
    let ceiling = project.state().safety.venue_ceiling_hz;
    let run = |project: &mut LoroProject, action: ProjectAction| {
        project.execute_all(&[action]).unwrap();
        let safety = project.state().safety;
        (safety.venue_ceiling_hz, safety.panic)
    };
    assert_eq!(run(&mut project, S::SetVenueCeiling { hz: 2.0 }.into()), (2.0, false));
    assert_eq!(run(&mut project, S::Panic.into()), (2.0, true));
    assert_eq!(
        run(&mut project, ProjectAction::History(HistoryAction::Undo)),
        (ceiling, true),
        "undone, still dark"
    );
    assert_eq!(run(&mut project, S::ClearPanic.into()), (ceiling, false));
    assert_eq!(
        run(&mut project, ProjectAction::History(HistoryAction::Redo)),
        (2.0, false),
        "done again, still lit"
    );
}

/// A safety rule a newer app wrote loses only itself; a strobe ceiling that
/// can't be read is the strictest, not none.
#[test]
fn a_safety_rule_that_cant_be_read_doesnt_lift_the_others() {
    let read = |rules: serde_json::Value| {
        let doc = LoroDoc::new();
        write_song_value(&doc, SAFETY, &serde_json::Value::Null, &rules).unwrap();
        read_safety(&doc)
    };
    let strobe = serde_json::json!({ "max_hz": 4.0, "enabled": false });
    let kept = read(serde_json::json!({ "strobe": strobe, "venue_ceiling_hz": 5.0, "on_stop": { "Swirl": 3 } }));
    assert_eq!((kept.strobe.max_hz, kept.strobe.enabled, kept.venue_ceiling_hz), (4.0, false, 5.0));
    assert_eq!(kept.on_stop, light_safety::OnStop::default());
    let unread = read(serde_json::json!({ "strobe": { "per_minute": 90 }, "venue_ceiling_hz": 10.0 }));
    assert_eq!(unread.venue_ceiling_hz, light_safety::BROADCAST_MAX_HZ);
    assert_eq!(read("none".into()).venue_ceiling_hz, light_safety::BROADCAST_MAX_HZ);
    let house = serde_json::json!({ "target": { "Group": "House" }, "max_level": 0.2, "min_level": 0.0, "survives_blackout": false });
    let some = read(serde_json::json!({ "protected": [house, { "target": { "Orbit": 1 } }] }));
    assert_eq!(some.protected.len(), 1, "the one that reads still holds");
}
