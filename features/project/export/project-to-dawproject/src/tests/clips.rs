//! Items as clips, and back.

use audio_item::AudioItem;
use effect_chains::old::{ChainSlots, EffectId, Slot};
use effect_chains::{BlockId, Owner};
use item::{Fade, StretchMarker};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use routing::{Send, SendId, Tap};
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};

use super::*;
use crate::What;

/// The one item of a song of `item`, written and read.
fn one(item: Item) -> Item {
    let back = through(&song(vec![item], |_| {})).project;
    assert_eq!(back.items.all().len(), 1);
    back.items.all()[0].clone()
}

#[test]
fn an_audio_item_keeps_its_place_its_looks_and_its_sound() {
    let content = AudioItem {
        gain: 0.5,
        pan: -0.5,
        ..AudioItem::new("Audio/hit.wav")
    };
    let item = Item {
        offset: 1.25,
        muted: true,
        fade_in: Fade {
            seconds: 0.1,
            ..Fade::default()
        },
        fade_out: Fade {
            seconds: 0.2,
            ..Fade::default()
        },
        name: "Hit & run".into(),
        notes: "keep \"this\"".into(),
        color: Some(0x12_34_56),
        ..content.item(ItemId(1), TrackId(1), 3.5, 2.0)
    };
    assert_eq!(one(item.clone()), item);
}

#[test]
fn a_rate_and_stretch_markers_come_back() {
    let faster = Item {
        rate: 1.5,
        offset: 0.5,
        ..audio(1, 1.0, 2.0)
    };
    let back = one(faster);
    assert!((back.rate - 1.5).abs() < 1e-9 && (back.offset - 0.5).abs() < 1e-9, "{back:?}");
    assert!(back.stretch_markers.is_empty());

    let pinned = |position, source| StretchMarker {
        position,
        source,
        slope: 0.0,
    };
    let stretched = Item {
        stretch_markers: vec![pinned(0.0, 0.0), pinned(1.0, 1.5), pinned(2.0, 2.0)],
        ..audio(1, 1.0, 2.0)
    };
    assert_eq!(one(stretched.clone()).stretch_markers, stretched.stretch_markers);
}

#[test]
fn a_file_goes_round_in_one_item() {
    let item = Item {
        loop_source: true,
        offset: 4.0,
        ..audio(1, 0.0, 25.0)
    };
    assert_eq!(one(item.clone()), item);
    // One that ends before the file does only looks different.
    let short = Item {
        loop_source: true,
        ..audio(1, 0.0, 5.0)
    };
    assert!(!one(short).loop_source);
}

/// Notes and controllers, over a tempo that moves.
#[test]
fn notes_and_controllers_come_back_to_the_tick() {
    let mut content = MidiItem::new();
    content.notes.insert(
        NoteId(1),
        Note {
            channel: 9,
            release: 12,
            ..Note::new(0, 480, 36, 100)
        },
    );
    content.notes.insert(NoteId(2), Note::new(1441, 7, 38, 1));
    let messages = [
        Message::Controller { controller: 1, value: 64 },
        Message::PitchBend { value: -8192 },
        Message::PitchBend { value: 8191 },
        Message::ChannelPressure { pressure: 127 },
        Message::PolyPressure { note: 36, pressure: 3 },
        Message::Program { program: 5 },
    ];
    for (n, message) in (1..).zip(messages) {
        let body = Body::Channel {
            channel: 9,
            message,
            shape: CurveShape::Square,
        };
        content.events.insert(EventId(n), Event { at: n as i64 * 100, body });
    }
    let ramp = TempoPoint {
        at: 1.0,
        bpm: 90.0,
        signature: Some(TimeSignature::new(3, 4)),
        shape: TempoShape::Linear,
        tension: 0.0,
    };
    let end = TempoPoint {
        at: 5.0,
        bpm: 150.0,
        signature: None,
        shape: TempoShape::Hold,
        tension: 0.0,
    };
    let project = song(vec![content.item(ItemId(1), TrackId(1), 2.0, 2.0)], |parts| {
        parts.tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [ramp, end]);
    });
    let opened = through(&project);
    assert_eq!(opened.not_carried, []);
    let item = &opened.project.items.all()[0];
    assert!(
        (item.position - 2.0).abs() < 1e-9 && (item.length - 2.0).abs() < 1e-9 && item.offset.abs() < 1e-9,
        "{item:?}"
    );
    let back = MidiItem::of(item).expect("a MIDI item");
    assert_eq!(back.notes, content.notes);
    let mut played: Vec<Event> = back.events.into_values().collect();
    played.sort_by_key(|event| event.at);
    assert_eq!(played, content.events.into_values().collect::<Vec<_>>());
    let points = opened.project.tempo.points();
    assert_eq!(points.len(), 2);
    for (back, was) in points.iter().zip(project.tempo.points()) {
        assert!((back.at - was.at).abs() < 1e-9, "{back:?}");
        assert_eq!((back.bpm, back.shape, back.signature), (was.bpm, was.shape, was.signature));
    }
}

#[test]
fn sends_outputs_and_a_plug_in_with_its_state_come_back() {
    use base64::Engine as _;
    let state = plugin_host::State::vst3(b"the component's", b"and the controller's");
    let state = base64::engine::general_purpose::STANDARD.encode(&state.0);
    let effect = EffectId::new("vst3:0123456789ABCDEF0123456789ABCDEF");
    let project = song(vec![], |parts| {
        parts.tracks.extend([entry(2, "Room"), entry(3, "Bus")]);
        parts.sends = vec![
            Send {
                gain: 0.5,
                pan: 0.5,
                tap: Tap::PreFader,
                output: Some(false),
                ..Send::to_track(SendId(1), TrackId(1), TrackId(2))
            },
            Send {
                output: Some(true),
                ..Send::to_track(SendId(2), TrackId(2), TrackId(3))
            },
        ];
        parts.parent_send_off = vec![TrackId(2)];
        parts.fx = vec![ChainSlots {
            chain: Owner::Track(TrackId(1)),
            slots: vec![Slot {
                enabled: false,
                state: Some(state.clone()),
                ..Slot::new(BlockId(1), effect.clone(), "A Compressor")
            }],
        }];
    });
    let out = written(&project);
    assert_eq!(out.not_written, []);
    assert_eq!(out.files.len(), 1);
    let opened = through(&project);
    assert_eq!(opened.not_carried, []);
    let back = opened.project;
    let routed = |project: &ProjectState| -> Vec<_> {
        let sends = project.routing.sends().iter();
        sends
            .map(|send| (send.from, send.to_track_id(), send.gain, send.pan, send.tap))
            .collect::<Vec<_>>()
    };
    // The way out is written as the track's destination, and comes first or
    // last as it is read: the same two all the same.
    assert_eq!(routed(&back), routed(&project));
    assert_eq!(back.routing.parent_send_off(), project.routing.parent_send_off());
    let slots = effect_chains::slots::slots_of(back.effects.chain(Owner::Track(TrackId(1))).expect("its chain")).expect("a list");
    assert_eq!(
        (slots[0].effect.clone(), slots[0].state.clone(), slots[0].enabled),
        (effect, Some(state), false)
    );
}

/// What the format has no place for is said, each thing by its item.
#[test]
fn what_it_cannot_hold_is_listed() {
    let mut inverted = audio(1, 0.0, 1.0);
    audio_item::set_inverted(&mut inverted.data, true);
    let backwards = Item {
        reversed: true,
        ..audio(2, 2.0, 1.0)
    };
    let cue = Item::new(ItemId(3), TrackId(1), "lighting", 4.0, 1.0);
    let said: Vec<String> = written(&song(vec![inverted, backwards, cue], |_| {}))
        .not_written
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(said.len(), 3, "{said:?}");
    let whats: Vec<What> = written(&song(
        vec![Item {
            pitch: 2.0,
            ..audio(1, 0.0, 1.0)
        }],
        |_| {},
    ))
    .not_written
    .into_iter()
    .map(|entry| entry.what)
    .collect();
    assert_eq!(whats, [What::ItemSettings]);
}
