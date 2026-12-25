//! MIDI items through the engine: a track's MIDI reaches its MIDI outlet on
//! the frames worked out by hand, through the real graph; and the click as
//! MIDI (`midi-conventions`) is heard in an offline render, each click on
//! its note's frame.

use super::studio_parts;
use crate::{Config, Output};
use item::{ItemAction, ItemId, KindPlayer};
use midi::{Midi, MidiEvent};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click, count};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use midi_item_player::MidiItems;
use processor::Format;
use project::{Parts, Project, ProjectState};
use project_graph::{Makes, Plays, Role};
use time::{Block, SampleRate};
use track::{Track, TrackAction, TrackId};
use transport::{TransportAction, TransportState};

const RATE: SampleRate = SampleRate::constant(48_000);

/// A MIDI item on track 1 at `position` for `length` seconds, holding
/// `notes` (start in ticks, pitch, velocity), each a trigger long.
fn midi_item(position: f64, length: f64, notes: &[(i64, u8, u8)], role: Option<MidiRole>) -> item::Item {
    let mut content = MidiItem::new();
    for (n, (start, pitch, velocity)) in notes.iter().enumerate() {
        content
            .notes
            .insert(NoteId(n as u64), Note::new(*start, TRIGGER_LENGTH, *pitch, *velocity));
    }
    let mut item = content.item(ItemId(1), TrackId(1), position, length);
    if let Some(role) = role {
        role.write_into(&mut item.data);
    }
    item
}

#[test]
fn a_tracks_midi_reaches_its_midi_outlet_through_the_graph_on_its_frames() {
    // At 1 s, on beat 0 and beat 1.5 of its content: 1.0 s and 1.75 s at 120 bpm.
    let item = midi_item(1.0, 2.0, &[(0, 60, 100), (3 * Q / 2, 64, 90)], None);
    let project = ProjectState::from(Parts {
        tracks: vec![Track::new(TrackId(1), "Keys").into()],
        items: vec![item.clone()],
        ..Parts::default()
    });
    let part = MidiItems { rate: RATE };
    let plays = [Plays {
        kind: part.kind(),
        outputs: part.outputs(),
    }];
    let described = project_graph::describe(&project, &Makes::players(&plays));
    let outlet_role = Role::MidiOutlet(TrackId(1));
    assert!(described.has_node(&outlet_role), "a track holding MIDI has a MIDI outlet");

    // Make the transport, the player and the outlet, and what joins them.
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 64,
    };
    let (mut graph, mut real_time) = graph_engine::graph(format, 8);
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(RATE, 120.0));
    let (processor, player) = part.player();
    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert(Role::Transport, graph.add(transport_processor).unwrap());
    nodes.insert(
        Role::Player {
            track: TrackId(1),
            kind: midi_item::KIND,
        },
        graph.add_boxed(processor).unwrap(),
    );
    nodes.insert(outlet_role, graph.add_outlet::<Midi>().unwrap());
    for connection in described.connections() {
        if let (Some(from), Some(to)) = (nodes.get(&connection.from), nodes.get(&connection.to)) {
            graph.connect(*from, connection.output, *to, connection.input).unwrap();
        }
    }
    graph.commit().unwrap();
    let song = item::Song::new(&project.tempo, &project.timebases);
    player.follow(&[&item], &song);
    transport.execute(TransportAction::Play).unwrap();

    let outlet = nodes[&outlet_role];
    let mut heard = Vec::new();
    let mut block = Block::new(0, 256, RATE);
    while block.start < 3 * 48_000 {
        real_time.process(&block).unwrap();
        let out = real_time.output::<Midi>(outlet, 0).expect("the outlet's output");
        heard.extend(out.iter().map(|event| (block.start + u64::from(event.offset), event.bytes)));
        block = block.next();
    }
    // A trigger is a sixteenth: 240 ticks, 0.125 s, 6,000 frames.
    assert_eq!(
        heard,
        [
            (48_000, MidiEvent::note_on(0, 0, 60, 100).bytes),
            (54_000, MidiEvent::note_off(0, 0, 60).bytes),
            (84_000, MidiEvent::note_on(0, 0, 64, 90).bytes),
            (90_000, MidiEvent::note_off(0, 0, 64).bytes),
        ]
    );
}

/// The left channel of a rendered WAV file.
fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// The frames where a sound starts: not silent, after silence.
fn onsets(left: &[f32]) -> Vec<usize> {
    (0..left.len())
        .filter(|n| left[*n] != 0.0 && (*n == 0 || left[n - 1] == 0.0))
        .collect()
}

#[test]
fn the_click_as_midi_is_heard_on_the_frames_worked_out_by_hand() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    // A bar of the click from 0.25 s at 120 bpm: the accent on content beat 0,
    // beats on 1, 2 and 3, so 0.25, 0.75, 1.25 and 1.75 s; and a spoken count
    // note on beat 0.5, which isn't the click's and isn't heard.
    let notes = [
        (0, click::ACCENT, click::ACCENT_VELOCITY),
        (Q / 2, count::note(1).unwrap(), count::VELOCITY),
        (Q, click::BEAT, click::VELOCITY),
        (2 * Q, click::BEAT, click::VELOCITY),
        (3 * Q, click::BEAT, click::VELOCITY),
    ];
    let actions = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Click"),
        }
        .into(),
        ItemAction::AddItem {
            item: midi_item(0.25, 2.0, &notes, Some(MidiRole::Click)),
        }
        .into(),
    ];
    engine.project.execute_all(actions).unwrap();
    let (wav, frames) = engine.render_song_wav().unwrap();
    assert_eq!(frames, 108_000, "the song ends where the item does, 2.25 s");
    let played = left(wav);
    let starts = onsets(&played);
    assert_eq!(starts, [12_000, 36_000, 60_000, 84_000]);
    let accent = played[12_000] / played[36_000];
    let expected = f32::from(click::ACCENT_VELOCITY) / f32::from(click::VELOCITY);
    assert!(
        (accent - expected).abs() < 1e-5,
        "the accent is as much louder as its velocity: {accent}"
    );
}

/// Two takes of the click on two lanes: what plays is the lane chosen, or a
/// comp's parts of each, never both at once.
#[test]
fn of_a_midi_tracks_takes_only_what_is_chosen_is_heard() {
    use comping::{Area, CompId, CompingAction, Lane, LaneId};
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let on = |action| {
        project::ProjectAction::Lanes(project::lanes::LaneAction {
            owner: project::lanes::Owner::Track(TrackId(1)),
            action,
        })
    };
    let lane = |id, name| {
        let lane = Lane::new(LaneId(id), name);
        on(CompingAction::AddLane { lane, at: None })
    };
    // The first on every beat, the second half a beat later.
    let take = |id: u64, late: i64| {
        let notes: Vec<_> = (0..4).map(|n| (n * Q + late, click::BEAT, click::VELOCITY)).collect();
        let item = item::Item {
            id: ItemId(id),
            lane: Some(LaneId(id)),
            ..midi_item(0.25, 2.0, &notes, Some(MidiRole::Click))
        };
        ItemAction::AddItem { item }.into()
    };
    let track = Track::new(TrackId(1), "Click");
    let actions = vec![
        TrackAction::AddTrack { track }.into(),
        lane(1, "1"),
        lane(2, "2"),
        take(1, 0),
        take(2, Q / 2),
        on(CompingAction::PlayLane { lane: LaneId(2) }),
    ];
    engine.project.execute_all(actions).unwrap();
    let heard = || onsets(&left(engine.render_song_wav().unwrap().0));
    assert_eq!(heard(), [24_000, 48_000, 72_000, 96_000], "the second take");
    let id = CompId(1);
    let area = |start, end, lane| {
        let area = Area {
            fade_in: 0.01,
            fade_out: 0.01,
            ..Area::new(start, end, LaneId(lane))
        };
        on(CompingAction::AddCompArea { comp: id, area })
    };
    let comp = vec![
        on(CompingAction::CreateComp { id, name: "Best".into() }),
        area(0.25, 1.25, 1),
        area(1.25, 2.25, 2),
    ];
    engine.project.execute_all(comp).unwrap();
    // The first take's third note is on the edge: it's the second's there.
    assert_eq!(heard(), [12_000, 36_000, 72_000, 96_000], "the first take, then the second");
    // Half the tempo from 1 s: the second take's third beat and a half is
    // 1.5 s on, wherever the comp cuts it.
    let slower = tempo_map::TempoAction::AddTempoPoint {
        point: tempo_map::TempoPoint::new(1.0, 60.0),
    };
    engine.project.execute_all(vec![slower.into()]).unwrap();
    let whole = on(CompingAction::AuditionLane { lane: Some(LaneId(2)) });
    engine.project.execute_all(vec![whole]).unwrap();
    let take = heard();
    engine
        .project
        .execute_all(vec![on(CompingAction::AuditionLane { lane: None })])
        .unwrap();
    let comped = heard();
    let areas = engine.project.state().comping(project::lanes::Owner::Track(TrackId(1)));
    let edge = (areas.comps()[0].areas[1].start * 48_000.0) as usize;
    let after = |all: &[usize]| all.iter().copied().filter(|at| *at >= edge).collect::<Vec<_>>();
    assert!(!after(&take).is_empty(), "{take:?} from {edge}");
    assert_eq!(after(&comped), after(&take), "from the edge on, the second take's own notes");
}

#[test]
fn the_click_without_its_role_is_ordinary_midi_and_silent_until_an_instrument_plays_it() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    let actions = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Keys"),
        }
        .into(),
        ItemAction::AddItem {
            item: midi_item(0.0, 1.0, &[(0, click::ACCENT, 127)], None),
        }
        .into(),
    ];
    engine.project.execute_all(actions).unwrap();
    let (wav, _) = engine.render_song_wav().unwrap();
    assert!(left(wav).iter().all(|sample| *sample == 0.0));
}
