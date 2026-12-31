//! A REAPER project read, written and read again is the same project, for
//! every session fixture in the tree (`rpp`'s `tests/fixtures/sessions`);
//! writing it again gives the same text; and what the writer can't hold is
//! listed, never dropped.

use std::path::Path;

use crate::{What, write};
use project::ProjectState;

pub(super) fn read(text: &str) -> ProjectState {
    let file = rpp::parse_project_text(text).expect("the text parses");
    ProjectState::default()
        .apply_all(&rpp_to_project::open(&file).actions)
        .expect("the project builds")
}

#[test]
fn every_session_fixture_reads_back_as_the_same_project() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/sessions");
    let mut names: Vec<_> = std::fs::read_dir(&fixtures)
        .expect("the fixtures")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "RPP"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 6, "the six session fixtures");
    for path in names {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let first = read(&std::fs::read_to_string(&path).expect("it reads"));
        let written = write(&first);
        assert_eq!(written.not_written, [], "{name}: everything in it is written");
        let second = read(&written.text);
        assert_eq!(second, first, "{name}: read, written and read again, the same project");
        assert_eq!(write(&second).text, written.text, "{name}: written again, the same text");
    }
}

#[test]
fn what_it_cannot_write_is_listed() {
    let text = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <TRACK
    NAME "Synth"
  >
  <TRACK
    NAME "Bass"
    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 0 -1 ''
  >
>
"#;
    // An item of a kind REAPER has none like.
    let cue = item::Item {
        kind: "lighting".into(),
        data: item::KindData::default(),
        ..hit(1, None)
    };
    let written = write(&read(text).apply_all(&[add(cue)]).expect("a cue"));
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        said.iter().any(|what| matches!(what, What::Kind { kind } if kind == "lighting")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|what| matches!(what, What::Sends { .. })),
        "a receive is written: {said:?}"
    );
}

/// An item's takes are all written, the one that plays chosen; one tuned
/// plays untuned in REAPER, and says so.
#[test]
fn the_take_that_plays_is_written_and_tuning_is_listed() {
    use audio_item::AudioItem;
    use comping::{CompingAction, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    use track::{Track, TrackId};
    use vocal_tuning::{Note, NoteEdit, NoteId, Tuning};

    let note = Note {
        id: NoteId(1),
        start: 0.0,
        end: 1.0,
        sung: 57.2,
        confidence: 0.9,
        edit: NoteEdit {
            shift: -0.2,
            ..NoteEdit::NONE
        },
    };
    let tuning = Tuning {
        notes: vec![note],
        bypass: false,
    };
    let mut item = AudioItem::new("Media/a.wav").item(item::ItemId(1), TrackId(1), 0.0, 4.0);
    let second = tuning.write_into(&AudioItem::new("Media/b.wav").to_data());
    item.takes = vec![item::Take::new(LaneId(2), 1.5, second)];
    let lanes = |action| {
        let owner = Owner::Item(item::ItemId(1));
        project::ProjectAction::Lanes(LaneAction { owner, action })
    };
    let lane = |id, name: &str| CompingAction::AddLane {
        lane: Lane::new(LaneId(id), name),
        at: None,
    };
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Lead")], [item]);
    let song = song.apply_all(&[lanes(lane(1, "1")), lanes(lane(2, "2"))]).unwrap();
    let first = write(&song.apply_all(&[lanes(CompingAction::PlayLane { lane: LaneId(1) })]).unwrap());
    assert!(first.text.contains("a.wav") && first.text.contains("b.wav"), "{}", first.text);
    assert!(!first.text.contains("TAKE SEL"), "the first plays:\n{}", first.text);
    assert!(!first.not_written.iter().any(|entry| entry.what == What::Tuning));
    let second = write(&song.apply_all(&[lanes(CompingAction::PlayLane { lane: LaneId(2) })]).unwrap());
    assert!(second.text.contains("a.wav") && second.text.contains("TAKE SEL"), "{}", second.text);
    assert!(second.text.contains("SOFFS 1.5"), "{}", second.text);
    let said: Vec<&What> = second.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        said.contains(&&What::Tuning) && !said.iter().any(|what| matches!(what, What::Takes { .. })),
        "{said:?}"
    );
}

/// A folder whose tracks don't follow it can't be written as REAPER nests
/// folders (by order), and says so.
#[test]
fn a_folder_whose_tracks_dont_follow_it_is_listed() {
    use track::{Track, TrackId};
    let drums = Track::new(TrackId(1), "Drums");
    let bass = Track::new(TrackId(2), "Bass");
    let kick = Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(3), "Kick")
    };
    let project = ProjectState::from_parts([drums, bass, kick], []);
    let said: Vec<What> = write(&project).not_written.into_iter().map(|entry| entry.what).collect();
    assert!(said.contains(&What::FolderOrder), "{said:?}");
}

/// A track with an envelope of every kind the writer holds, an automation
/// item on its pool, and a mode (#1127's export).
const ENVELOPES: &str = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <POOLEDENV
    ID 3
    NAME ""
    SRCLEN 4
    PPT 0 0.25 0 0 0
    PPT 2 0.5 5 0 0 0 0.4
    PPT 4 0.75 0 0 0
  >
  <TRACK
    NAME "Vox"
    AUTOMODE 2
    <VOLENV2
      EGUID {11111111-1111-1111-1111-111111111111}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 80 0
      ARM 1
      DEFSHAPE 0 -1 -1
      VOLTYPE 1
      PT 0 1 0
      PT 1.5 0.5 5 0 0 0 -0.6
      PT 3 0.25 2
      PT 10 1 0
      POOLEDENVINST 3 4 4 0 1 0 0.5 1 1 0 0 1 0 0 0 0
    >
    <PANENV2
      EGUID {22222222-2222-2222-2222-222222222222}
      ACT 0 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
      PT 2 -0.25 1
    >
    <MUTEENV
      EGUID {33333333-3333-3333-3333-333333333333}
      ACT 1 -1
      VIS 0 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 1 -1 -1
      PT 0 1 1
      PT 4 0 1
    >
    <WIDTHENV
      EGUID {44444444-4444-4444-4444-444444444444}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 1 0
      PT 2 0 3
    >
    <VOLENV3
      EGUID {55555555-5555-5555-5555-555555555555}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
    >
  >
>
"#;

#[test]
fn an_import_then_export_keeps_every_point_shape_and_tension() {
    let first = read(ENVELOPES);
    assert_eq!(first.automation.envelopes().len(), 5, "the five envelopes read");
    let written = write(&first);
    assert_eq!(written.not_written, [], "every envelope is written:\n{}", written.text);
    for chunk in [
        "<VOLENV2",
        "<PANENV2",
        "<MUTEENV",
        "<WIDTHENV",
        "<VOLENV3",
        "VOLTYPE 1",
        "AUTOMODE 2",
    ] {
        assert!(written.text.contains(chunk), "{chunk} in:\n{}", written.text);
    }
    let second = read(&written.text);
    assert_eq!(second.automation, first.automation, "the same envelopes:\n{}", written.text);
    assert_eq!(second, first, "read, written and read again, the same project");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

#[test]
fn pooled_items_survive_a_round_trip() {
    let first = read(ENVELOPES);
    assert_eq!(first.automation_items.items().len(), 1);
    let written = write(&first);
    assert!(written.text.contains("<POOLEDENV"), "{}", written.text);
    assert!(written.text.contains("POOLEDENVINST 3 "), "{}", written.text);
    let second = read(&written.text);
    assert_eq!(
        second.automation_items, first.automation_items,
        "the same pool and item:\n{}",
        written.text
    );
}

/// Two tracks into a bus: a receive of each kind REAPER's line holds
/// (taps, mono, polarity, a mono run, four channels into 3/4, MIDI from one
/// channel onto another, MIDI only), one with its volume, pan and mute
/// envelopes, and a hardware output.
const SENDS: &str = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <TRACK
    NAME "Vox"
    HWOUT 2 0 0.25 0 0 0 0 -1 -1
  >
  <TRACK
    NAME "Keys"
  >
  <TRACK
    NAME "Bus"
    AUXRECV 0 0 0.5 -0.25 0 0 0 0 0 -1 -1 -1 ''
    <AUXVOLENV
      EGUID {33333333-3333-3333-3333-333333333333}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
      PT 4 1 0
    >
    <AUXPANENV
      EGUID {44444444-4444-4444-4444-444444444444}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
    >
    <AUXMUTEENV
      EGUID {55555555-5555-5555-5555-555555555555}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 1 -1 -1
      PT 0 1 1
      PT 2 0 1
    >
    AUXRECV 1 1 1 0 1 1 1 1024 4096 -1 35 -1 ''
    AUXRECV 1 3 1 0 0 0 0 -1 2 -1 0 -1 ''
    <VOLENV2
      EGUID {66666666-6666-6666-6666-666666666666}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 1 0
    >
  >
>
"#;

#[test]
fn a_send_envelope_lands_on_the_send_and_comes_back() {
    let first = read(SENDS);
    assert_eq!(first.routing.sends().len(), 4, "three receives and a hardware output");
    let first_send = first
        .routing
        .sends()
        .iter()
        .find(|send| send.from == track::TrackId(1) && send.to_track_id().is_some())
        .expect("Vox into Bus")
        .id;
    for target in [
        automation::Target::SendVolume(first_send),
        automation::Target::SendPan(first_send),
        automation::Target::SendMute(first_send),
    ] {
        assert!(first.automation.on(&target.address()).is_some(), "{target:?} read");
    }
    let written = write(&first);
    assert_eq!(written.not_written, [], "every send is written:\n{}", written.text);
    let second = read(&written.text);
    assert_eq!(second.routing, first.routing, "the same sends:\n{}", written.text);
    assert_eq!(
        second.automation, first.automation,
        "the same envelopes, on the same sends:\n{}",
        written.text
    );
    assert_eq!(second, first, "read, written and read again, the same project");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// Tempo maps REAPER saved: steps, ramps, curves bent both ways, tempos from
/// 40 to 300 and a meter change. Each point comes back as it was, and so
/// does where every beat falls.
#[test]
fn tempo_maps_reaper_saved_are_written_back_point_for_point() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures");
    let (mut curved, mut metered) = (0, 0);
    for name in ["tempo-calibration.RPP", "tempo-calibration-edge.RPP", "tempo-map-advanced.RPP"] {
        let first = read(&std::fs::read_to_string(fixtures.join(name)).expect("the fixture"));
        let points = first.tempo.points();
        assert!(points.len() > 5, "{name}: it has a tempo map");
        curved += points.iter().filter(|point| point.tension != 0.0).count();
        metered += points.iter().filter(|point| point.signature.is_some()).count();
        let written = write(&first);
        let second = read(&written.text);
        assert_eq!(second.tempo, first.tempo, "{name}:\n{}", written.text);
        assert_eq!(write(&second).text, written.text, "{name}: written again, the same text");
    }
    assert!(curved > 0 && metered > 0, "{curved} curves, {metered} meters");
}

/// The first change after the start: a point at 0 holds the tempo before
/// it, as in every map REAPER saves, and every beat stays where it was.
#[test]
fn a_tempo_map_with_no_point_at_the_start_is_given_one() {
    use tempo_map::{TempoAction, TempoPoint, TempoShape, TimeSignature};
    let waltz = TempoPoint {
        signature: Some(TimeSignature::new(3, 4)),
        shape: TempoShape::Linear,
        ..TempoPoint::new(2.0, 90.0)
    };
    let first = ProjectState::default()
        .apply_all(&[
            TempoAction::SetSongTempo { bpm: 120.0 }.into(),
            TempoAction::AddTempoPoint { point: waltz }.into(),
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(6.0, 150.0),
            }
            .into(),
        ])
        .unwrap();
    let written = write(&first);
    assert!(written.text.contains("PT 0.000000000000 120.0000000000 1\n"), "{}", written.text);
    // 3/4: 4 times 65,536, and 3.
    assert!(
        written.text.contains("PT 2.000000000000 90.0000000000 0 262147 0 1 0 "),
        "{}",
        written.text
    );
    let second = read(&written.text);
    assert_eq!(second.tempo.points().len(), 3);
    for tenth in 0..100 {
        let at = time::Seconds(f64::from(tenth) / 10.0);
        assert_eq!(second.tempo.beats_at(at), first.tempo.beats_at(at), "{at:?}");
        assert_eq!(second.tempo.signature_at(at), first.tempo.signature_at(at), "{at:?}");
    }
    assert!(!write(&ProjectState::default()).text.contains("TEMPOENVEX"), "no changes, no map");
}

/// Every meter the tempo map takes, up to 65,535 over 65,535: a denominator
/// from 32,768 up sets the number's top bit.
#[test]
fn a_meter_at_the_edge_of_its_sixteen_bits_is_written_and_read_back() {
    use tempo_map::{TempoAction, TempoPoint, TimeSignature};
    let meters = [
        (3, 32_767),
        (3, 32_768),
        (u32::from(u16::MAX), 1),
        (1, u32::from(u16::MAX)),
        (u32::from(u16::MAX), u32::from(u16::MAX)),
    ];
    for (beats, unit) in meters {
        let point = TempoPoint {
            signature: Some(TimeSignature::new(beats, unit)),
            ..TempoPoint::new(0.0, 120.0)
        };
        let first = ProjectState::default()
            .apply(&TempoAction::AddTempoPoint { point }.into())
            .expect("the contract takes it");
        let written = write(&first);
        let encoded = format!(
            "PT 0.000000000000 120.0000000000 1 {} ",
            u64::from(unit) * 65_536 + u64::from(beats)
        );
        assert!(written.text.contains(&encoded), "{encoded} in:\n{}", written.text);
        assert_eq!(read(&written.text).tempo.points(), first.tempo.points(), "{beats}/{unit}");
    }
}

/// REAPER keeps an automation item's place in quarter notes beside its
/// seconds: through the tempo map, now that it's in the file.
#[test]
fn an_automation_item_after_a_tempo_change_sits_on_its_beat() {
    let halved = read(ENVELOPES)
        .apply(
            &tempo_map::TempoAction::AddTempoPoint {
                point: tempo_map::TempoPoint::new(2.0, 60.0),
            }
            .into(),
        )
        .unwrap();
    let written = write(&halved);
    // From 4 s for 4 s: 4 quarters to the change, 2 after it, then 4 long.
    let line = written.text.lines().find(|line| line.contains("POOLEDENVINST")).expect("its item");
    let fields: Vec<f64> = line
        .split_whitespace()
        .skip(1)
        .map(|field| field.parse().expect("a number"))
        .collect();
    assert_eq!((fields[1], fields[2]), (4.0, 4.0), "in seconds: {line}");
    assert_eq!((fields[9], fields[10]), (6.0, 4.0), "in quarter notes: {line}");
}

#[test]
fn a_send_reapers_lines_cannot_hold_is_listed() {
    use routing::{Channels, Routing, Send, SendId};
    use track::{Track, TrackId};
    let mut project = ProjectState::from_parts([Track::new(TrackId(1), "Vox"), Track::new(TrackId(2), "Bus")], []);
    let odd = Send {
        audio: Some(Channels { start: 0, count: 3 }),
        ..Send::to_track(SendId(1), TrackId(1), TrackId(2))
    };
    let mono_out = Send {
        mono: true,
        ..Send::to_hardware(SendId(2), TrackId(1))
    };
    let plain = Send::to_track(SendId(3), TrackId(1), TrackId(2));
    project.routing = Routing::from_parts([odd, mono_out, plain], [], &project.tracks);
    let written = write(&project);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(said.iter().any(|what| matches!(what, What::Sends { count: 2 })), "{said:?}");
    assert_eq!(written.text.matches("AUXRECV").count(), 1, "the one it can hold:\n{}", written.text);
    assert!(!written.text.contains("HWOUT"), "{}", written.text);
}

/// `project` with every envelope timed in beats, through its tempo map.
fn in_beats(project: &ProjectState) -> ProjectState {
    let actions: Vec<project::ProjectAction> = project
        .automation
        .envelopes()
        .iter()
        .map(|envelope| {
            automation::AutomationAction::SetEnvelopeTime {
                id: envelope.id,
                time: automation::EnvelopeTime::Beats,
                tempo: project.tempo.clone(),
            }
            .into()
        })
        .collect();
    let timed = project.apply_all(&actions).expect("each is timed in beats");
    assert!(
        timed
            .automation
            .envelopes()
            .iter()
            .all(|envelope| envelope.time == automation::EnvelopeTime::Beats)
    );
    timed
}

/// REAPER keeps an envelope's points in seconds: one timed in beats is
/// written where it plays, whatever it's on. A receive's three, then a
/// track's, the master's, an item's and an effect's in projects REAPER saved.
#[test]
fn envelopes_timed_in_beats_are_written_as_the_same_ones_timed_in_seconds() {
    let fixture = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../import/rpp/tests/fixtures/envelopes")
            .join(name);
        std::fs::read_to_string(path).expect("the fixture")
    };
    for text in [
        SENDS.to_string(),
        fixture("reaper-saved-envelopes.RPP"),
        fixture("reaper-saved-parmenv.RPP"),
    ] {
        let seconds = read(&text);
        assert!(seconds.automation.envelopes().len() >= 4, "it has envelopes");
        let (from_beats, from_seconds) = (write(&in_beats(&seconds)), write(&seconds));
        assert_eq!(from_beats.text, from_seconds.text);
        assert_eq!(from_beats.not_written, from_seconds.not_written);
    }
}

/// Through a tempo that halves at 2 s: beats 4, 5 and 6 are 2, 3 and 4 s in.
#[test]
fn a_beat_timed_envelope_follows_the_tempo_map_to_its_seconds() {
    use automation::{Envelope, EnvelopeId, EnvelopeTime, Target};
    use curve::{Point, Shape};
    use track::{Track, TrackId};
    let points = [(0.0, 1.0), (4.0, 0.5), (5.0, 0.25), (6.0, 1.0)].map(|(at, value)| Point {
        shape: Shape::Linear,
        ..Point::new(at, value)
    });
    let mut project = ProjectState::from_parts([Track::new(TrackId(1), "Vox")], [])
        .apply_all(&[
            tempo_map::TempoAction::SetSongTempo { bpm: 120.0 }.into(),
            tempo_map::TempoAction::AddTempoPoint {
                point: tempo_map::TempoPoint::new(2.0, 60.0),
            }
            .into(),
        ])
        .unwrap();
    project.automation = automation::Automation::from_envelopes([Envelope {
        time: EnvelopeTime::Beats,
        points: points.to_vec(),
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)).address())
    }]);
    let written = write(&project);
    assert!(
        !written.not_written.iter().any(|entry| matches!(entry.what, What::Envelopes { .. })),
        "{:?}",
        written.not_written
    );
    let back = read(&written.text);
    let [envelope] = back.automation.envelopes() else {
        panic!("one envelope:\n{}", written.text)
    };
    assert_eq!(envelope.time, EnvelopeTime::Seconds);
    let read_back: Vec<(f64, f64)> = envelope.points.iter().map(|point| (point.at, point.value)).collect();
    assert_eq!(read_back, [(0.0, 1.0), (2.0, 0.5), (3.0, 0.25), (4.0, 1.0)]);
    assert_eq!(
        project.automation.envelopes()[0].time,
        EnvelopeTime::Beats,
        "the project itself is left as it is"
    );
}

/// The curve each envelope of `project` plays, sampled in seconds.
fn heard(project: &ProjectState) -> Vec<Vec<f64>> {
    let play = |envelope| automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
    let curves = project.automation.envelopes().iter().map(play);
    curves
        .map(|points| {
            let at = |n: u32| curve::value_at(&points, f64::from(n) * 0.013).expect("a point");
            (0..1_000).map(at).collect()
        })
        .collect()
}

/// Its items and their pool count beats with it: written with them, each
/// where it plays, at another tempo than the usual 120 too.
#[test]
fn a_beat_timed_envelopes_automation_items_are_written_where_they_play() {
    for bpm in ["120", "90"] {
        let project = in_beats(&read(&ENVELOPES.replace("TEMPO 120 ", &format!("TEMPO {bpm} "))));
        let written = write(&project);
        assert_eq!(written.not_written, [], "{}", written.text);
        assert!(written.text.contains("POOLEDENVINST 3 "), "{}", written.text);
        let back = read(&written.text);
        assert_eq!(back.automation_items.items().len(), 1);
        for (n, (was, is)) in heard(&project).iter().zip(heard(&back)).enumerate() {
            for (k, (was, is)) in was.iter().zip(is).enumerate() {
                assert!(
                    (was - is).abs() < 1e-4,
                    "at {bpm}, envelope {n}, sample {k}: {was} against {is}\n{}",
                    written.text
                );
            }
        }
    }
}

/// One pool can't count both beats and seconds: the envelope timed in beats
/// is listed, the one in seconds written.
#[test]
fn a_pool_played_in_beats_and_in_seconds_is_listed() {
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, PoolId};
    let mut project = in_beats(&read(ENVELOPES));
    let mut pan = project.automation.envelopes()[1].clone();
    assert_eq!(project.automation_items.on(pan.id).count(), 0);
    pan.time = automation::EnvelopeTime::Seconds;
    let item = AutomationItem::new(AutomationItemId(99), pan.id, PoolId(3), 0.0, 1.0);
    project.automation.put(pan);
    project = project
        .apply_all(&[AutomationItemAction::AddAutomationItem { item }.into()])
        .expect("placed");
    let written = write(&project);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(said.iter().any(|what| matches!(what, What::Envelopes { count: 1 })), "{said:?}");
    assert!(!written.text.contains("<VOLENV2"), "{}", written.text);
    assert!(written.text.contains("<PANENV2"), "{}", written.text);
}

/// The master's envelopes under the names REAPER 7.86 saves them by (a
/// project it was given each in, saved by it): its trim and width beside
/// its volume and pan. The one before its effects has no place here while
/// the one after them is there: noted, and the rest still opens.
#[test]
fn the_masters_trim_and_width_envelopes_are_written_and_read_back() {
    use parameters::{Address, Holder, strip};
    let envelope = |name: &str, value: f64| {
        format!(
            "  <{name}\n    ACT 1 -1\n    VIS 1 1 1\n    LANEHEIGHT 0 0\n    ARM 0\n    DEFSHAPE 0 -1 -1\n    PT 0 {value} 0\n    PT 2 0.5 0\n  >\n"
        )
    };
    let named = [
        ("MASTERVOLENV", 0.1),
        ("MASTERVOLENV2", 0.2),
        ("MASTERPANENV2", 0.3),
        ("MASTERWIDTHENV2", 0.4),
        ("MASTERVOLENV3", 0.6),
    ];
    let blocks: String = named.iter().map(|(name, value)| envelope(name, *value)).collect();
    let first = read(&format!("<REAPER_PROJECT 0.1 \"7.86\" 0\n  TEMPO 120 4 4 0\n{blocks}>\n"));
    let start = |parameter: &str| {
        let envelope = first.automation.on(&Address::new(Holder::Master, parameter));
        envelope.map(|envelope| envelope.points[0].value)
    };
    assert_eq!(start(strip::VOLUME), Some(0.2), "the one after the effects");
    assert_eq!(start(strip::PAN), Some(-0.3), "REAPER's pan turned over");
    assert_eq!(start(strip::WIDTH), Some(0.4));
    assert_eq!(start(strip::TRIM_VOLUME), Some(0.6));
    let written = write(&first);
    assert_eq!(written.not_written, []);
    for name in ["<MASTERVOLENV2", "<MASTERPANENV2", "<MASTERWIDTHENV2", "<MASTERVOLENV3"] {
        assert!(written.text.contains(name), "{name} in:\n{}", written.text);
    }
    let second = read(&written.text);
    assert_eq!(second.automation, first.automation);
}

/// A project REAPER saved with an LFO, a parameter link and audio control
/// on ReaEQ: Studio plays the gains unmodulated and says so, and gives
/// REAPER back every `<PROGRAMENV>` as it wrote it.
#[test]
fn a_parameters_modulation_goes_back_as_reaper_wrote_it() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-parameter-modulation.RPP");
    let original = std::fs::read_to_string(path).expect("the fixture");
    let modulation = |text: &str| -> Vec<String> {
        let mut inside = false;
        let lines = text.lines().map(str::trim).filter(|line| {
            inside |= line.starts_with("<PROGRAMENV");
            let is = inside;
            inside &= *line != ">";
            is
        });
        lines.map(str::to_owned).collect()
    };
    let first = read(&original);
    let written = write(&first);
    assert_eq!(modulation(&written.text), modulation(&original), "{}", written.text);
    assert_eq!(modulation(&original).len(), 10 + 8 + 14, "all three");
    let second = read(&written.text);
    assert_eq!(second.effects, first.effects);
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): a track's
/// hardware output with volume (fader-scaled), pan and mute envelopes,
/// each with a bezier. They land on the output's send, are written straight
/// after its `HWOUT` line as REAPER wrote them, and read back as they were.
#[test]
fn a_hardware_outputs_envelopes_are_written_after_its_line() {
    use automation::Target;
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-hardware-output-envelopes.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    let [output] = first.routing.sends() else {
        panic!("one hardware output: {:?}", first.routing.sends())
    };
    assert!(output.to_track_id().is_none(), "out of the sound card");
    let values = |target: Target| -> Vec<f64> {
        let envelope = first.automation.on(&target.address()).unwrap_or_else(|| panic!("{target:?} read"));
        envelope.points.iter().map(|point| point.value).collect()
    };
    assert_eq!(values(Target::SendVolume(output.id)), [0.5, 1.0, 0.5], "gains");
    assert_eq!(values(Target::SendPan(output.id)), [0.5, -0.5, 0.5], "REAPER's pan turned over");
    assert_eq!(
        values(Target::SendMute(output.id)),
        [0.0, 1.0, 0.0],
        "REAPER's mute turned over: 1 plays"
    );

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Envelopes { .. } | What::Sends { .. })),
        "the output and its envelopes are written: {said:?}"
    );
    let text = &written.text;
    let line = text.find("HWOUT 2 ").expect("the output's line");
    let at = |chunk: &str| text.find(chunk).unwrap_or_else(|| panic!("{chunk} in:\n{text}"));
    assert!(
        line < at("<HWVOLENV") && at("<HWVOLENV") < at("<HWPANENV") && at("<HWPANENV") < at("<HWMUTEENV"),
        "after its line, in REAPER's order:\n{text}"
    );
    let volume = &text[at("<HWVOLENV")..at("<HWPANENV")];
    assert!(volume.contains("VOLTYPE 1"), "fader-scaled, as REAPER saved it:\n{volume}");
    assert!(volume.contains("PT 0.000000 0.500000 0"), "{volume}");
    assert!(text[at("<HWPANENV")..].contains("PT 0.000000 -0.500000 0"), "REAPER's pan:\n{text}");
    assert!(
        text[at("<HWMUTEENV")..].contains("PT 0.000000 1.000000 0"),
        "REAPER's mute:\n{text}"
    );

    let second = read(text);
    assert_eq!(second.routing, first.routing, "the same output");
    assert_eq!(
        second.automation, first.automation,
        "the same envelopes, on the same output:\n{text}"
    );
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved itself (`rpp`'s `tests/fixtures/envelopes`): a
/// track's volume and pan envelopes, the master's (`MASTERVOLENV2`,
/// `MASTERPANENV2`), an item's volume envelope, and ReaEQ with one of its
/// parameter's envelopes. Every envelope is written as REAPER keeps it, the
/// effect's with its effect over its parameter's range, and reads back as
/// it was.
#[test]
fn the_masters_and_an_items_envelopes_are_written_as_reaper_saved_them() {
    use automation::Target;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-envelopes.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    let item = first.items.all().first().expect("the tone item").id;
    let on = |project: &ProjectState, target: Target| project.automation.on(&target.address()).cloned().map(|envelope| envelope.points);
    for target in [Target::MasterVolume, Target::MasterPan, Target::ItemVolume(item)] {
        assert!(on(&first, target.clone()).is_some(), "{target:?} read from REAPER's file");
    }
    let written = write(&first);
    // As REAPER reads them: a pan mode with its law's flags, and a curved
    // point's fourth field 1 (without either, REAPER renders the written
    // file differently from its own).
    for line in ["  PANMODE 3", "  PANLAWFLAGS 3", "      PT 2.000000 0.500000 5 1 0 0 -0.6"] {
        assert!(written.text.contains(&format!("\n{line}\n")), "{line} in:\n{}", written.text);
    }
    for chunk in ["  <MASTERVOLENV2", "  <MASTERPANENV2", "      <VOLENV"] {
        assert!(written.text.contains(&format!("\n{chunk}\n")), "{chunk} in:\n{}", written.text);
    }
    let second = read(&written.text);
    let item_again = second.items.all().first().expect("the item, again").id;
    assert_eq!(on(&second, Target::MasterVolume), on(&first, Target::MasterVolume));
    assert_eq!(on(&second, Target::MasterPan), on(&first, Target::MasterPan));
    assert_eq!(on(&second, Target::ItemVolume(item_again)), on(&first, Target::ItemVolume(item)));
    let track = first.tracks.all().first().expect("Vox").id;
    for target in [Target::Volume(track), Target::Pan(track)] {
        assert_eq!(on(&second, target.clone()), on(&first, target.clone()), "{target:?}");
    }
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Effects { .. })),
        "ReaEQ, a VST2, is written: {said:?}"
    );
    assert!(
        !said.iter().any(|what| matches!(what, What::Envelopes { .. })),
        "every envelope is written: {said:?}"
    );
    assert!(written.text.contains("<PARMENV "), "ReaEQ's parameter envelope:\n{}", written.text);
    let parameter = |project: &ProjectState| {
        let envelope = project
            .automation
            .envelopes()
            .iter()
            .find(|envelope| matches!(Target::from_address(&envelope.target), Some(Target::Parameter { .. })));
        envelope.map(|envelope| (envelope.points.clone(), envelope.range))
    };
    assert!(parameter(&first).is_some(), "ReaEQ's envelope read");
    assert_eq!(parameter(&second), parameter(&first), "its points and range, again");
}

#[test]
fn a_track_without_an_fx_line_plays_its_chain() {
    let text = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Vox\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n      BYPASS 0 0 0\n      <JS utility/volume \"\"\n        0 0 - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - -\n      >\n      WAK 0 0\n    >\n  >\n>\n";
    let project = read(text);
    let chain = project.effects.chains().first().expect("Vox's chain");
    assert!(!chain.chain.bypass, "no FX line: the chain plays, as REAPER plays it");
}

/// A project REAPER saved with JS effects that `@serialize` (`rpp`'s
/// `tests/fixtures/js-serialize.RPP`): each track's chain is written as
/// REAPER keeps it (`<JS path "">`, its slider line, its `<JS_SER>`), and
/// reads back as the same effects, their state byte for byte.
#[test]
fn js_effects_are_written_with_their_sliders_and_serialized_state() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/js-serialize.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    assert!(!first.effects.chains().is_empty(), "the fixture's chains are read");
    let written = write(&first);
    assert!(
        written.text.contains("      <JS dynamics/general_dynamics \"\"\n"),
        "{}",
        written.text
    );
    assert!(written.text.contains("      <JS_SER\n"), "{}", written.text);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Effects { .. })),
        "every JS effect is written: {said:?}"
    );
    let second = read(&written.text);
    assert_eq!(second.effects, first.effects, "the same chains, their state byte for byte");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A chain holding a block the writer can't write yet (one of Studio's
/// own) isn't written in part: it's listed whole, its JS effect with it.
#[test]
fn a_chain_with_a_block_it_cant_write_is_listed_whole() {
    use effect_chains::{
        BlockId, EffectChains, OwnedChain, Owner,
        old::{EffectId, Slot},
    };
    use track::{Track, TrackId};
    let mut project = ProjectState::from_parts([Track::new(TrackId(1), "Vox")], []);
    let js = Slot {
        state: Some("MCAt".into()),
        ..Slot::new(BlockId(1), EffectId::new("js:utility/volume"), "JS: Volume")
    };
    let own = Slot::new(BlockId(2), EffectId::new("fts:reverb"), "Reverb");
    let chain = effect_chains::slots::chain_of("Vox", &[js, own]).expect("a chain");
    project.effects = EffectChains::from_parts(
        [OwnedChain {
            owner: Owner::Track(TrackId(1)),
            chain,
        }],
        |_| true,
    );
    let written = write(&project);
    assert!(!written.text.contains("<FXCHAIN"), "not half written:\n{}", written.text);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(said.iter().any(|what| matches!(what, What::Effects { count: 2 })), "{said:?}");
}

/// A project REAPER saved with a VST3 (FabFilter Pro-Q 4, its output
/// level moved): its chain is written with the VST3 named by its class id
/// and its state in REAPER's chunk, and reads back as the same effects,
/// the component's and controller's state byte for byte.
#[test]
fn a_vst3_is_written_by_its_class_id_with_its_state_in_reapers_chunk() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-vst3.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    let written = write(&first);
    assert!(
        written
            .text
            .contains("      <VST \"VST3: Pro-Q 4 (FabFilter)\" \"\" 0 \"\" 0{ED57BD725C60467EA64DD2F400758B6F} \"\"\n"),
        "{}",
        written.text
    );
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Effects { .. })),
        "the VST3 is written: {said:?}"
    );
    let second = read(&written.text);
    assert_eq!(second.effects, first.effects, "the same chain, its state byte for byte");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved with a CLAP (Pro-Q 4), an Audio Unit (Apple's
/// AULowpass) and a VST2 (ReaEQ), one per track: each is written as REAPER
/// finds it (a CLAP by its id with its stream, an AU by its name with its
/// lines, REAPER's own effect as it was), and reads back as the same
/// effects, their state byte for byte.
#[test]
fn a_clap_an_au_and_a_vst2_are_written_as_reaper_finds_them() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-formats.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    let written = write(&first);
    for header in [
        "      <CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\n        <STATE\n",
        "      <AU \"AU: AULowpass (Apple)\" \"Apple: AULowpass\" \"\" 0 0 0\n",
        // As REAPER wrote it: Studio's EQ plays it, untouched.
        "      <VST \"VST: ReaEQ (Cockos)\" reaeq.vst.dylib 0 \"\" 1919247729<",
    ] {
        assert!(written.text.contains(header), "{header} in:\n{}", written.text);
    }
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Effects { .. })),
        "every effect is written: {said:?}"
    );
    let second = read(&written.text);
    assert_eq!(second.effects, first.effects, "the same chains, their state byte for byte");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved with one parameter envelope on each of a VST3
/// (Pro-Q 4's output, 0 to 1), a CLAP (Pro-Q 4's, -1 to 1), an Audio Unit
/// (AULowpass's cutoff, 10 to 23 760 Hz, its points at 500 and 5 000 Hz)
/// and a VST2 (ReaEQ's gain): each is written with its effect, its header
/// the range it was read with and its points in the parameter's own units
/// again, curves and all. (REAPER, rendering this file and the one written,
/// hears no difference.)
#[test]
fn a_parameters_envelope_is_written_with_its_effect_in_the_parameters_own_units() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-parmenv.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::Envelopes { .. } | What::Effects { .. })),
        "all written: {said:?}"
    );
    for header in [
        "<PARMENV 556 0 1 0.5\n",
        "<PARMENV 556 -1 1 0\n",
        "<PARMENV 0 10 23760 11885\n",
        "<PARMENV 1:_Gain_Low_Shelf 0 1 0.25 ",
    ] {
        assert!(written.text.contains(header), "{header} in:\n{}", written.text);
    }
    // The AU's points in hertz, a curve's tension kept.
    for point in ["PT 0.000000 500.000000 0", "PT 0.800000 5000.000000 5 1 0 0 -0.6"] {
        assert!(written.text.contains(point), "{point} in:\n{}", written.text);
    }
    let second = read(&written.text);
    // ReaEQ's is two on Studio's EQ, whose shelf's Q goes with its gain.
    assert_eq!(second.automation.envelopes().len(), 5);
    for (before, after) in first.automation.envelopes().iter().zip(second.automation.envelopes()) {
        assert_eq!((&after.points, after.range), (&before.points, before.range), "read back the same");
    }
}

/// A project REAPER saved with a tone through two stock JS effects, an
/// envelope on three of their sliders in the sliders' own units (the
/// volume's -150 to 150 dB, the dynamics' detector gain, -40 to 40, and
/// wet mix, -150 to 24), every point shape: each is written with its JS
/// effect over the range it was read with, its points in decibels again,
/// and reads back the same. (REAPER, rendering this file and the one
/// written, hears no difference.)
#[test]
fn a_js_sliders_envelope_is_written_with_its_effect_in_the_sliders_own_units() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-js-envelopes.RPP");
    let first = read(&std::fs::read_to_string(&path).expect("the fixture"));
    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::Envelopes { .. } | What::Effects { .. })),
        "all written: {said:?}"
    );
    for header in ["<PARMENV 0 -150 150 0\n", "<PARMENV 1 -40 40 0\n", "<PARMENV 8 -150 24 0\n"] {
        assert!(written.text.contains(header), "{header} in:\n{}", written.text);
    }
    for point in [
        "PT 0.000000 -18.000000 0",
        "PT 0.800000 12.000000 5 1 0 0 -0.6",
        "PT 2.400000 -3.000000 1",
    ] {
        assert!(written.text.contains(point), "{point} in:\n{}", written.text);
    }
    // After the JS block and before its WAK, as REAPER keeps it.
    let volume = written.text.find("<JS utility/volume").expect("the volume");
    let envelope = written.text.find("<PARMENV 0 -150 150 0").expect("its envelope");
    let wak = written.text[volume..].find("WAK 0 0").expect("its WAK") + volume;
    assert!(volume < envelope && envelope < wak, "{}", written.text);
    let second = read(&written.text);
    assert_eq!(second.automation.envelopes().len(), 3);
    for (before, after) in first.automation.envelopes().iter().zip(second.automation.envelopes()) {
        assert_eq!((&after.points, after.range), (&before.points, before.range), "read back the same");
    }
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): on the
/// master ReaEQ, one of its gains enveloped, then JS volume, its slider
/// enveloped; a track recording through ReaEQ, a gain moved, then JS
/// volume at -6 dB. The
/// master's chain is written as the project's `<MASTERFXLIST>`, the input
/// chain as the track's `<FXCHAIN_REC>`, each with its effects' states and
/// envelopes, and both read back as they were.
#[test]
fn the_masters_effects_and_an_input_chain_are_written_back() {
    use effect_chains::Owner;
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-master-and-input-effects.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    let track = first.tracks.all()[0].id;
    let slots = |owner: Owner| -> Vec<String> {
        let chain = first.effects.chain(owner).unwrap_or_else(|| panic!("{owner:?}'s chain"));
        chain.lanes[0]
            .blocks
            .iter()
            .map(|block| block.kind.processor().to_string())
            .collect()
    };
    assert_eq!(slots(Owner::Master).len(), 2, "ReaEQ, then JS volume: {:?}", slots(Owner::Master));
    assert!(slots(Owner::Master)[1].starts_with("js:"), "{:?}", slots(Owner::Master));
    assert_eq!(
        slots(Owner::Input(track)).len(),
        2,
        "ReaEQ, then JS volume: {:?}",
        slots(Owner::Input(track))
    );
    assert!(first.effects.chain(Owner::Track(track)).is_none(), "the track's own chain is empty");
    assert_eq!(
        first.automation.envelopes().len(),
        3,
        "the volume's, and ReaEQ's: the shelf's Q goes with its gain on Studio's EQ"
    );

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::Effects { .. } | What::Envelopes { .. })),
        "every effect and envelope is written: {said:?}"
    );
    let text = &written.text;
    let at = |chunk: &str| text.find(chunk).unwrap_or_else(|| panic!("{chunk} in:\n{text}"));
    assert!(text.contains("  MASTER_FX 1\n  <MASTERFXLIST\n"), "{text}");
    assert!(
        at("<MASTERFXLIST") < at("<VST \"VST: ReaEQ")
            && at("<VST \"VST: ReaEQ") < at("<JS utility/volume")
            && at("<JS utility/volume") < at("<TRACK"),
        "{text}"
    );
    assert!(
        text.contains("<PARMENV 1:_Gain_Low_Shelf 0 1 0.25"),
        "ReaEQ's gain, as REAPER wrote it:\n{text}"
    );
    assert!(text.contains("<PARMENV 1 -150 150 0"), "the slider's own range:\n{text}");
    let input = &text[at("<FXCHAIN_REC")..];
    assert!(at("<TRACK") < at("<FXCHAIN_REC"), "{text}");
    assert!(
        input.contains("<VST \"VST: ReaEQ") && input.contains("<JS utility/volume \"\"\n        -6 0 "),
        "{input}"
    );
    assert!(!text.contains("<FXCHAIN\n"), "no chain of the track's own:\n{text}");

    let second = read(text);
    assert_eq!(second.effects, first.effects, "the same chains:\n{text}");
    assert_eq!(second.automation, first.automation, "the same envelopes:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): ReaEQ on a
/// track, its low shelf's gain enveloped, and on that envelope an
/// automation item from 1 s to 3 s with its own points, played at 1.5×,
/// its baseline and amplitude moved, looped. The item plays into the
/// Studio EQ's lane; the envelope is written as REAPER had it, the item
/// (`POOLEDENVINST`) in the `<PARMENV>` with its pool, and reads back as it
/// was. Once the lane is changed, REAPER's isn't written, and is listed.
#[test]
fn an_automation_item_on_an_effects_envelope_is_written_with_it() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-effect-envelope-items.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    // The band's gain; its Q goes with it, a little.
    let moves = |envelope: &&automation::Envelope| {
        let values = || envelope.points.iter().map(|point| point.value);
        values().fold(f64::MIN, f64::max) - values().fold(f64::MAX, f64::min)
    };
    let envelope = first
        .automation
        .envelopes()
        .iter()
        .max_by(|a, b| moves(a).total_cmp(&moves(b)))
        .expect("the band's gain");
    assert_eq!(first.automation_items.items(), [], "played into the lane");
    let on_the_item = envelope.points.iter().filter(|point| (1.0..=3.0).contains(&point.at)).count();
    assert!(on_the_item > 2, "{:?}", envelope.points);

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::Effects { .. } | What::Envelopes { .. })),
        "the effect and its envelope are written: {said:?}"
    );
    let text = &written.text;
    let at = |chunk: &str| text.find(chunk).unwrap_or_else(|| panic!("{chunk} in:\n{text}"));
    assert!(at("<POOLEDENV") < at("<TRACK"), "the pool, in the project:\n{text}");
    let parameter = &text[at("<PARMENV 1:_Gain_Low_Shelf 0 1 0.25")..];
    let parameter = &parameter[..parameter.find("WAK").expect("the slot's end")];
    assert!(parameter.contains("POOLEDENVINST "), "the item, in its envelope:\n{parameter}");

    let second = read(text);
    assert_eq!(second.automation_items, first.automation_items, "the same pool and item:\n{text}");
    assert_eq!(second.automation, first.automation, "the same envelope:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");

    let changed = first
        .apply_all(&[project::ProjectAction::Automation(
            automation::AutomationAction::SetEnvelopeBypassed {
                id: envelope.id,
                bypassed: true,
            },
        )])
        .expect("switched off");
    let written = write(&changed);
    assert!(
        written.text.contains("<VST \"VST: ReaEQ") && !written.text.contains("<PARMENV"),
        "{}",
        written.text
    );
    assert!(written.not_written.iter().any(|entry| matches!(entry.what, What::Envelopes { .. })));
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): a Key
/// track sending only into a 4-channel Bus's channels 3 and 4; on Bus,
/// Pro-C 3 (VST3) on its own pins, its sidechain on, so keyed by channels
/// 3 and 4, then Pro-Q 4 (CLAP) whose first input pin reads channels 1
/// and 3. The chain is written: the track's `NCHAN`, each plug-in on the
/// pins REAPER gave it (the VST3's in its header, the CLAP's moved ones
/// in its `<IN_PINS>`), the key with them, and it reads back as it was.
#[test]
fn a_keyed_chain_on_a_wide_track_is_written_on_its_pins() {
    use effect_chains::Owner;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-keyed-chain.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    let bus = first.tracks.all()[1].id;
    let chain = first.effects.chain(Owner::Track(bus)).expect("Bus's chain");
    assert_eq!((chain.inputs, chain.outputs), (4, 4), "Bus carries four channels");
    let blocks: Vec<_> = chain.lanes.iter().flat_map(|lane| &lane.blocks).collect();
    assert_eq!(blocks.len(), 2, "{blocks:#?}");
    assert_eq!(
        blocks[0].key.as_deref(),
        Some("sidechain:3-4"),
        "Pro-C is keyed by channels 3 and 4"
    );
    assert!(blocks.iter().all(|block| block.pins.is_some()), "each on its pins: {blocks:#?}");

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Effects { .. })),
        "every effect is written: {said:?}"
    );
    let text = &written.text;
    assert!(text.contains("    NCHAN 4\n"), "{text}");
    assert!(
        text.contains("        <IN_PINS\n          PIN 0 0 2\n          PIN 4\n"),
        "the CLAP's moved pins:\n{text}"
    );

    let second = read(text);
    assert_eq!(second.effects, first.effects, "the same chain, pins and key:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): ReaEQ on
/// a tone track, a band's gain moved, and ReaEQ's own bypass enveloped
/// (on, bypassed from 1 s to 2 s, on). REAPER saves it as `16:bypass`,
/// past ReaEQ's parameters; it's written `0:bypass` (REAPER finds it by
/// its name) and reads back as it was.
#[test]
fn an_effects_own_bypass_envelope_is_written_with_it() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-effect-bypass-envelope.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    assert_eq!(first.automation.envelopes().len(), 1, "the bypass envelope");

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::Effects { .. } | What::Envelopes { .. })),
        "every effect and envelope is written: {said:?}"
    );
    let text = &written.text;
    assert!(text.contains("<PARMENV 0:bypass 0 1 0.5\n"), "{text}");

    let second = read(text);
    assert_eq!(second.automation, first.automation, "the same envelope:\n{text}");
    assert_eq!(second.effects, first.effects, "the same chain:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`), items in
/// beats by default (`TIMELOCKMODE 1`), two tracks with their settings
/// moved: A coloured, in beats (position only), dual pan, armed on the
/// pair 3/4, monitoring auto, recording nothing (monitoring only), MIDI to
/// device 2 channel 5, its item at 1.5× and 2 semitones up, its pitch
/// kept, in time; B coloured, on mono input 2, monitoring off, its item at
/// 0.75×, its pitch not kept, in beats; the master in REAPER's balance
/// pan mode. Every one is written and reads back as it was.
#[test]
fn a_tracks_and_an_items_settings_are_written() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-track-and-item-settings.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    let [a, b] = [0, 1].map(|n| first.tracks.all()[n].id);
    let strip = first.mixer.strip(a);
    assert!(
        strip.armed && strip.monitoring == mixer::Monitoring::Auto && strip.record == mixer::Record::MonitorOnly,
        "{strip:?}"
    );
    assert_eq!(strip.input, Some(mixer::Input::Stereo { channel: 2 }));
    assert_eq!(first.mixer.strip(b).input, Some(mixer::Input::Audio { channel: 1 }));
    assert!(
        first
            .items
            .all()
            .iter()
            .any(|item| item.rate == 1.5 && item.pitch == 2.0 && item.preserve_pitch),
        "{:?}",
        first.items.all()
    );

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said
            .iter()
            .any(|what| matches!(what, What::TrackSettings | What::ItemSettings | What::MasterStrip)),
        "every setting is written: {said:?}"
    );
    let text = &written.text;
    for line in [
        "  TIMELOCKMODE 1\n",
        "    PEAKCOL 22685896\n",
        "    BEAT 2\n",
        "    PANMODE 6\n",
        "    VOLPAN 1 0 -1 -0.5 0.8\n",
        "    REC 1 1026 2 2 0 0 0 0\n",
        "    MIDIOUT 69 -1\n",
        "      BEAT 0\n",
        "      PLAYRATE 1.5 1 2 -1 0 0.0025\n",
        "      BEAT 1\n",
        "      PLAYRATE 0.75 0 0 -1 0 0.0025\n",
        "    REC 0 1 0 0 0 0 0 0\n",
    ] {
        assert!(text.contains(line), "{line:?} in:\n{text}");
    }

    let second = read(text);
    assert_eq!(second.mixer, first.mixer, "the same strips, the master's too:\n{text}");
    assert_eq!(second.timebases, first.timebases, "the same timebases:\n{text}");
    assert_eq!(second.items, first.items, "the same items:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): a track
/// in fixed lanes, the tone on lanes A, B and C at three levels, and a
/// comp lane C1 playing: its areas take 0–1 s from A, 1–2 s from B and
/// 2–3 s from C with 10 ms crossfades, and REAPER cut its items from them.
/// The lanes, the one playing, the comp and each item's lane are written
/// and read back as they were.
#[test]
fn a_tracks_fixed_lanes_and_its_comp_are_written() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-fixed-lanes-and-comp.RPP");
    let first = read(&std::fs::read_to_string(path).expect("the fixture"));
    let track = first.tracks.all()[0].id;
    let comping = first.compings.get(project::lanes::Owner::Track(track)).expect("its lanes");
    let names: Vec<&str> = comping.lanes().iter().map(|lane| lane.name.as_str()).collect();
    assert_eq!(names, ["C1", "A", "B", "C"]);
    assert_eq!(comping.comps().len(), 1, "{:?}", comping.comps());
    assert_eq!(comping.comps()[0].areas.len(), 3);
    assert!(first.items.all().iter().all(|item| item.lane.is_some()), "every item in a lane");

    let written = write(&first);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert!(
        !said.iter().any(|what| matches!(what, What::Lanes | What::ItemSettings)),
        "the lanes are written: {said:?}"
    );
    let text = &written.text;
    for line in [
        "    FREEMODE 2\n",
        "    LANESOLO 1 0 0 0 0 0 0 0\n",
        "    LANENAME \"C1\" \"A\" \"B\" \"C\"\n",
        "    ITEMLANES 4\n",
        "    LINKEDLANE 1 2 2 0 -1 0.01 0.01\n",
        "      YPOS 0.75 0.25 2\n",
    ] {
        assert!(text.contains(line), "{line:?} in:\n{text}");
    }

    let second = read(text);
    assert_eq!(second.compings, first.compings, "the same lanes and comp:\n{text}");
    // Their places in beats follow the project's timebase, written apart.
    let placed = |state: &ProjectState| -> Vec<item::Item> {
        state
            .items
            .all()
            .iter()
            .map(|item| item::Item {
                beats: None,
                ..item.clone()
            })
            .collect()
    };
    assert_eq!(placed(&second), placed(&first), "the same items, in the same lanes:\n{text}");
    assert_eq!(write(&second).text, written.text, "written again, the same text");
}

/// A take's rating and its markers, which REAPER keeps as one thing.
#[test]
fn a_takes_rating_and_its_markers_are_written() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-fixed-lanes-and-comp.RPP");
    let text = std::fs::read_to_string(path).expect("the fixture");
    let plain = read(&text);
    let marks = "      TKM 0 :)) 0 60\n      TKM 0.5 \"second verse\" 16777471 0.75\n      TKM 2 point 0\n      <SOURCE WAVE";
    let first = read(&text.replacen("      <SOURCE WAVE", marks, 1));
    let take = |project: &ProjectState| {
        let item = project
            .items
            .all()
            .iter()
            .find(|item| !item.takes.is_empty())
            .expect("a marked item");
        item.take(item.lane.expect("on a lane")).expect("its lane's take").clone()
    };
    let marked = take(&first);
    assert_eq!(marked.rating, Some(item::Rating::Up(2)));
    assert_eq!(
        marked
            .markers
            .iter()
            .map(|mark| (mark.at, mark.name.as_str(), mark.color, mark.length))
            .collect::<Vec<_>>(),
        [
            (0.0, ":))", None, Some(60.0)),
            (0.5, "second verse", Some(0xff_00_00), Some(0.75)),
            (2.0, "point", None, None)
        ]
    );
    let written = write(&first);
    assert_eq!(
        written.not_written.len(),
        write(&plain).not_written.len(),
        "nothing more is left out: {:?}",
        written.not_written
    );
    assert_eq!(take(&read(&written.text)), marked, "{}", written.text);
}

/// A comp made here plays as areas, on no lane of its own: written, it has
/// one, with what it comes to, and nothing else sounds in REAPER.
#[test]
fn a_comp_that_plays_is_written_on_a_lane_of_its_own_with_its_rides() {
    use comping::{Area, Comp, CompId, CompingAction, Lane, LaneId};
    use project::{ProjectAction, lanes};
    let track = track::TrackId(1);
    let owner = lanes::Owner::Track(track);
    let on = |action| ProjectAction::Lanes(lanes::LaneAction { owner, action });
    let take = |id, lane, file: &str| item::Item {
        lane: Some(LaneId(lane)),
        ..audio_item::AudioItem::new(file).item(item::ItemId(id), track, 1.0, 4.0)
    };
    let ride = automation::Envelope {
        points: vec![curve::Point::new(0.0, 1.0), curve::Point::new(4.0, 0.5)],
        ..automation::Envelope::new(automation::EnvelopeId(1), automation::Target::ItemVolume(item::ItemId(2)))
    };
    let comp = Comp::new(CompId(1), "Best");
    let project = ProjectState::from_parts([track::Track::new(track, "Snare")], [])
        .apply_all(&[
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(1), "A"),
                at: None,
            }),
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(2), "B"),
                at: None,
            }),
            item::ItemAction::AddItem { item: take(1, 1, "a.wav") }.into(),
            item::ItemAction::AddItem { item: take(2, 2, "b.wav") }.into(),
            automation::AutomationAction::AddEnvelope { envelope: ride }.into(),
            on(CompingAction::CreateComp {
                id: comp.id,
                name: comp.name,
            }),
            on(CompingAction::AddCompArea {
                comp: CompId(1),
                area: Area::new(1.0, 3.0, LaneId(1)),
            }),
            on(CompingAction::AddCompArea {
                comp: CompId(1),
                area: Area::new(3.0, 5.0, LaneId(2)),
            }),
        ])
        .expect("the project");
    let written = write(&project);
    assert_eq!(written.not_written, [], "all of it is written");
    let back = read(&written.text);
    let comping = back.compings.get(lanes::Owner::Track(back.tracks.all()[0].id)).expect("its lanes");
    let names: Vec<&str> = comping.lanes().iter().map(|lane| lane.name.as_str()).collect();
    assert_eq!(names, ["A", "B", "Best"]);
    assert_eq!(
        comping.active(),
        Some(comping::Choice::Lane(comping.lanes()[2].id)),
        "only the comp sounds"
    );
    let mut heard: Vec<&item::Item> = back
        .items
        .all()
        .iter()
        .filter(|item| item.lane == Some(comping.lanes()[2].id))
        .collect();
    heard.sort_by(|a, b| a.position.total_cmp(&b.position));
    let heard: Vec<_> = heard
        .iter()
        .map(|item| (item.id, item.position, item.length, item.offset))
        .collect();
    let [first, second] = heard[..] else { panic!("{heard:?}") };
    assert_eq!(
        ((first.1, first.2, first.3), (second.1, second.2, second.3)),
        ((1.0, 2.0, 0.0), (3.0, 2.0, 2.0))
    );
    // The second piece is as loud as its take was there: 0.75 at its start.
    let address = automation::Target::ItemVolume(second.0).address();
    let ride = back.automation.on(&address).expect("its ride");
    assert!((ride.value_at(0.0).unwrap() - 0.75).abs() < 1e-6, "{:?}", ride.points);
}

/// One track, "Snare", and what `actions` make on it.
fn snare(actions: impl IntoIterator<Item = project::ProjectAction>) -> ProjectState {
    let actions: Vec<_> = actions.into_iter().collect();
    ProjectState::from_parts([track::Track::new(track::TrackId(1), "Snare")], [])
        .apply_all(&actions)
        .expect("the project")
}

/// An item of the snare from 1 s to 5 s, on a lane or on none.
fn hit(id: u64, lane: Option<u64>) -> item::Item {
    item::Item {
        lane: lane.map(comping::LaneId),
        ..audio_item::AudioItem::new("a.wav").item(item::ItemId(id), track::TrackId(1), 1.0, 4.0)
    }
}

fn add(item: item::Item) -> project::ProjectAction {
    item::ItemAction::AddItem { item }.into()
}

fn comped(owner: project::lanes::Owner, action: comping::CompingAction) -> project::ProjectAction {
    project::ProjectAction::Lanes(project::lanes::LaneAction { owner, action })
}

fn lane_of(owner: project::lanes::Owner, id: u64, name: &str) -> project::ProjectAction {
    let lane = comping::Lane::new(comping::LaneId(id), name);
    comped(owner, comping::CompingAction::AddLane { lane, at: None })
}

fn said(project: &ProjectState) -> Vec<What> {
    write(project).not_written.into_iter().map(|entry| entry.what).collect()
}

const SNARE: project::lanes::Owner = project::lanes::Owner::Track(track::TrackId(1));

#[test]
fn an_item_that_plays_another_take_is_written_as_that_take_with_the_takes_ride() {
    use comping::{Area, CompId, CompingAction, LaneId};
    let takes = project::lanes::Owner::Item(item::ItemId(1));
    let other = audio_item::AudioItem::new("b.wav").to_data();
    let item = item::Item {
        takes: vec![item::Take::new(LaneId(2), 0.5, other)],
        ..hit(1, None)
    };
    let ride = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.25)],
        ..automation::Envelope::new(
            automation::EnvelopeId(1),
            automation::Target::TakeVolume {
                item: item::ItemId(1),
                lane: LaneId(2),
            },
        )
    };
    let project = snare([
        add(item),
        lane_of(takes, 1, "1"),
        lane_of(takes, 2, "2"),
        automation::AutomationAction::AddEnvelope { envelope: ride }.into(),
        comped(takes, CompingAction::PlayLane { lane: LaneId(2) }),
    ]);
    let written = write(&project);
    let back = read(&written.text);
    assert_eq!(back.items.all().len(), 1);
    let heard = &back.items.all()[0];
    let comping = back.compings.get(project::lanes::Owner::Item(heard.id)).expect("both its takes");
    assert_eq!(comping.lanes().len(), 2);
    let Some(comping::Choice::Lane(lane)) = comping.active() else {
        panic!("no take plays: {comping:?}");
    };
    assert_eq!(comping.lane_index(lane), Some(1), "the second plays");
    let (offset, data) = heard.content(lane);
    let source = audio_item::AudioItem::from_data(data).expect("a recording").source;
    assert!(format!("{source:?}").contains("b.wav"), "{source:?}");
    assert_eq!((heard.position, heard.length, offset), (1.0, 4.0, 0.5));
    let own = automation::Target::TakeVolume { item: heard.id, lane }.address();
    assert_eq!(back.automation.on(&own).expect("the take's ride").value_at(0.0), Some(0.25));
    assert_eq!(said(&project), [], "the ride and both takes are written");

    // A comp of the two: a second of the first, the rest the other's.
    let project = project
        .apply_all(&[
            comped(
                takes,
                CompingAction::CreateComp {
                    id: CompId(1),
                    name: "Best".into(),
                },
            ),
            comped(
                takes,
                CompingAction::AddCompArea {
                    comp: CompId(1),
                    area: Area::new(0.0, 1.0, LaneId(1)),
                },
            ),
            comped(
                takes,
                CompingAction::AddCompArea {
                    comp: CompId(1),
                    area: Area::new(1.0, 4.0, LaneId(2)),
                },
            ),
        ])
        .expect("a comp of takes");
    let back = read(&write(&project).text);
    let mut places: Vec<_> = back
        .items
        .all()
        .iter()
        .map(|item| (item.position, item.length, item.offset))
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(places, [(1.0, 1.0, 0.0), (2.0, 3.0, 1.5)]);
}

/// On no lane an item sounds whatever plays, locked or not; in REAPER it
/// has to be on the lane that plays.
#[test]
fn what_is_on_no_lane_is_written_on_the_lane_that_plays() {
    let locked = item::Item {
        locked: true,
        ..hit(2, None)
    };
    let project = snare([
        lane_of(SNARE, 1, "A"),
        lane_of(SNARE, 2, "B"),
        add(hit(1, Some(1))),
        add(locked),
        comped(SNARE, comping::CompingAction::PlayLane { lane: comping::LaneId(2) }),
    ]);
    let back = read(&write(&project).text);
    let comping = back.compings.get(SNARE).expect("its lanes");
    let playing = back
        .items
        .all()
        .iter()
        .filter(|item| comping.active() == item.lane.map(comping::Choice::Lane));
    assert_eq!(playing.count(), 1);
    assert_eq!(back.items.all().len(), 2);
}

#[test]
fn with_nothing_chosen_what_is_on_the_lanes_is_written_muted() {
    let project = snare([lane_of(SNARE, 1, "A"), add(hit(1, Some(1))), add(hit(2, None))]);
    let back = read(&write(&project).text);
    let muted: Vec<bool> = back.items.all().iter().map(|item| item.muted).collect();
    assert_eq!(muted, [true, false], "silent here, silent there");
}

/// A comp named as one of its lanes: its areas go onto its own new lane.
#[test]
fn a_comp_named_as_a_lane_is_written_under_a_name_of_its_own() {
    use comping::{Area, CompId, CompingAction, LaneId};
    let project = snare([
        lane_of(SNARE, 1, "A"),
        lane_of(SNARE, 2, "A (comp)"),
        add(hit(1, Some(1))),
        comped(
            SNARE,
            CompingAction::CreateComp {
                id: CompId(1),
                name: "A".into(),
            },
        ),
        comped(
            SNARE,
            CompingAction::AddCompArea {
                comp: CompId(1),
                area: Area::new(1.0, 5.0, LaneId(1)),
            },
        ),
    ]);
    let text = write(&project).text;
    assert!(
        text.contains("    LINKEDLANE 1 5 0 2 -1 0 0\n"),
        "from the first lane onto the third: {text}"
    );
    assert_eq!(text.matches("LINKEDLANE").count(), 1);
}

#[test]
fn an_edit_groups_hits_are_listed() {
    let group = editing::EditGroup::new(editing::EditGroupId(1), "Kit", editing::Preset::plain());
    let project = snare([editing::EditingAction::AddEditGroup { group }.into()]);
    assert_eq!(said(&project), [What::Edits { hits: 0 }]);
}

#[test]
fn an_edited_kits_comp_that_no_lane_is_named_as_leaves_the_lane_that_plays_written() {
    use comping::{CompId, CompingAction, Lane, LaneId};
    use project::{ProjectAction, lanes};
    let track = track::TrackId(1);
    let owner = lanes::Owner::Track(track);
    let on = |action| ProjectAction::Lanes(lanes::LaneAction { owner, action });
    let lane = |id, name| {
        on(CompingAction::AddLane {
            lane: Lane::new(LaneId(id), name),
            at: None,
        })
    };
    let laid = |id, lane| {
        let item = item::Item {
            lane: Some(LaneId(lane)),
            ..audio_item::AudioItem::new("a.wav").item(item::ItemId(id), track, 1.0, 4.0)
        };
        ProjectAction::from(item::ItemAction::AddItem { item })
    };
    let project = ProjectState::from_parts([track::Track::new(track, "Snare")], [])
        .apply_all(&[
            lane(1, "Source"),
            lane(2, "Edit"),
            laid(1, 1),
            laid(2, 2),
            on(CompingAction::CreateComp {
                id: CompId(1),
                name: "Best".into(),
            }),
            on(CompingAction::PlayLane { lane: LaneId(2) }),
        ])
        .expect("the project");
    let written = write(&project);
    let said: Vec<&What> = written.not_written.iter().map(|entry| &entry.what).collect();
    assert_eq!(said, [&What::Lanes], "the comp nothing plays is listed");
    assert!(written.text.contains("    LANESOLO 2 0 0 0 0 0 0 0\n"), "{}", written.text);
    assert_eq!(written.text.matches("      YPOS ").count(), 2);
    // Heard as it was recorded, to compare: its edit is written all the same.
    let mut kit = project.clone();
    let mut group = editing::EditGroup::new(editing::EditGroupId(1), "Kit", editing::Preset::plain());
    let (source, edit) = (LaneId(1), LaneId(2));
    group.tracks = vec![editing::GroupTrack {
        lanes: Some(editing::EditLanes { source, edit }),
        ..editing::GroupTrack::new(track, [])
    }];
    kit.editing = editing::Editing::from_groups([group]);
    let compared = kit.apply(&on(CompingAction::AuditionLane { lane: Some(source) })).expect("heard");
    assert!(write(&compared).text.contains("    LANESOLO 2 0 0 0 0 0 0 0\n"));
}

#[test]
fn an_items_pan_is_written() {
    let first = read(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"Overheads\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      VOLPAN 1 -0.3 1 -1\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n    >\n  >\n>\n",
    );
    let pan = |project: &ProjectState| audio_item::AudioItem::from_data(&project.items.all()[0].data).map(|audio| audio.pan);
    assert_eq!(pan(&first), Some(-0.3));
    let written = write(&first);
    assert!(written.not_written.is_empty(), "{:?}", written.not_written);
    assert_eq!(pan(&read(&written.text)), Some(-0.3));
}

/// REAPER's own effects play as Studio's, and are written as REAPER wrote
/// them while nothing is changed: every line of ReaEQ's block, bypassed
/// and offline as it was. One changed is Studio's own, which the text can't
/// hold, and is said.
#[test]
fn reapers_own_effects_are_written_back_as_reaper_wrote_them_until_changed() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-formats.RPP");
    let saved = std::fs::read_to_string(&path).expect("the fixture");
    let block = |text: &str| -> Vec<String> {
        let from = text.find("<VST \"VST: ReaEQ").expect("ReaEQ");
        text[from..]
            .lines()
            .map(|line| line.trim().to_owned())
            .take_while(|line| line != ">")
            .collect()
    };
    let mut project = read(&saved);
    assert_eq!(block(&write(&project).text), block(&saved), "line for line");

    let mut owned = project
        .effects
        .chains()
        .iter()
        .find(|owned| owned.chain.lanes[0].blocks[0].kind.processor().to_string() == "fts:eq")
        .expect("ReaEQ as Studio's EQ")
        .clone();
    owned.chain.lanes[0].blocks[0].params.insert("gain_2".into(), 4.5);
    let chains = project
        .effects
        .chains()
        .iter()
        .map(|other| if other.owner == owned.owner { owned.clone() } else { other.clone() })
        .collect::<Vec<_>>();
    project.effects = effect_chains::EffectChains::from_parts(chains, |_| true);
    let written = write(&project);
    assert!(!written.text.contains("ReaEQ"), "not REAPER's as it was");
    assert!(
        written.not_written.iter().any(|entry| matches!(entry.what, What::Effects { .. })),
        "{:?}",
        written.not_written
    );
}

/// An effect at less than all wet is written so (`WET`, as REAPER 7.86
/// writes it after the effect's block), and reads back.
#[test]
fn an_effects_wet_is_written_with_it() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/rpp/tests/fixtures/envelopes/reaper-saved-envelopes.RPP");
    let text = std::fs::read_to_string(path).expect("the fixture");
    let first = read(&text.replacen("      FLOATPOS", "      WET 0.3 0\n      FLOATPOS", 1));
    let wet = |project: &ProjectState| project.effects.chains()[0].chain.lanes[0].blocks[0].wet;
    assert_eq!(wet(&first), 0.3);
    let written = write(&first);
    assert!(written.text.contains("\n      WET 0.3 0\n"), "{}", written.text);
    let second = read(&written.text);
    assert_eq!((wet(&second), &second.effects), (0.3, &first.effects));
}

#[test]
fn named_mark_lanes_survive_an_exchange() {
    let project = read(
        r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  RULERLANE 1 8 "Sections" 0 -1
  RULERLANE 4 0 "Song start" 0 -1
  MARKER 1 1 "Downbeat" 0 0 1 B {00000000-0000-0000-0000-000000000000} 0 4
  MARKER 2 2 "Verse" 1 0 1 B {00000000-0000-0000-0000-000000000000} 0 1
  MARKER 2 6 "" 1
>"#,
    );
    assert_eq!(project.marks.lanes(), ["", "Sections", "", "", "Song start"]);
    assert_eq!(project.marks.markers()[0].lane, Some(4));
    assert_eq!(project.marks.regions()[0].lane, Some(1));
    assert_eq!(read(&write(&project).text).marks, project.marks);
}

#[test]
fn a_tracks_note_names_are_written_and_read_back() {
    let text = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  <TRACK
    NAME "Pads"
    <MIDINOTENAMES
      -1 36 "Low one" 0 36
      9 38 "2 of them" 0 38
      -1 129 "Wheel" 0 129
    >
  >
>
"#;
    let first = read(text);
    let track = first.tracks.all()[0].id;
    let names = first.note_maps.get(note_map::MapOwner::Track(track)).expect("its names");
    let said: Vec<_> = names.rows.iter().map(|row| (row.channel, row.pitch, row.name.as_str())).collect();
    assert_eq!(
        said,
        [(Some(9), 38, "2 of them"), (None, 36, "Low one")],
        "a controller's name is no note's"
    );
    let written = write(&first);
    assert_eq!(written.not_written, []);
    assert_eq!(read(&written.text), first);
}

/// REAPER has no snapshots placed in a song: the glide is an envelope there.
#[test]
fn a_placed_snapshot_is_written_as_automation() {
    use mix_snapshot::{SnapshotAction, SnapshotId};
    let id = SnapshotId(1);
    let track = track::TrackId(1);
    let gain = |gain| mixer::MixerAction::SetVolume { id: track.into(), gain };
    let take = SnapshotAction::TakeSnapshot {
        id,
        name: "Low".into(),
        scope: None,
        only: Some([mix_snapshot::Category::Volume].into()),
        parent: None,
    };
    let place = SnapshotAction::PlaceSnapshot { id, at: 4.0, glide: 2.0 };
    let song = ProjectState::from_parts([track::Track::new(track, "Pad")], [])
        .apply_all(&[gain(0.25).into(), take.into(), gain(1.0).into(), place.into()])
        .unwrap();
    let written = write(&song);
    let back = read(&written.text);
    let volume = automation::Target::Volume(back.tracks.all()[0].id).address();
    let ride = back.automation.on(&volume).expect("it's automated");
    assert_eq!([0.0, 4.0, 6.0, 9.0].map(|at| ride.value_at(at).unwrap()), [1.0, 1.0, 0.25, 0.25]);
}
