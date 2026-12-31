//! Every kind of item, and what an item does, written and read back.

use item::{Item, ItemId, KindValue, StretchMarker, TakeMarker};
use midi_item::{Body, MidiItem};
use project::ProjectState;
use track::{Track, TrackId};

use super::round_trip::read;
use crate::{What, write};

/// A track with `lines` on it.
fn track(lines: &str) -> String {
    format!("<REAPER_PROJECT 0.1 \"7.0/test\" 0\n  TEMPO 120 4 4 0\n  <TRACK\n    NAME \"Keys\"\n{lines}  >\n>\n")
}

/// `project` written, everything in it, and read back.
fn back(project: &ProjectState) -> ProjectState {
    let written = write(project);
    assert_eq!(written.not_written, [], "{}", written.text);
    let second = read(&written.text);
    assert_eq!(write(&second).text, written.text, "written again, the same text");
    second
}

/// One audio item, changed by `change`, written and read back: what it is.
fn audio(change: impl FnOnce(&mut Item)) -> Item {
    let mut item = audio_item::AudioItem::new("Media/a.wav").item(ItemId(1), TrackId(1), 1.0, 4.0);
    change(&mut item);
    let project = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], [item.clone()]);
    let read = back(&project).items.all()[0].clone();
    Item { name: item.name, ..read }
}

/// Everything a MIDI source holds: muted, released and overlapping notes,
/// each channel message, text, a key, a system message, notation on a note
/// and at a place, a tempo of its own and a shared pool.
const MIDI: &str = "    <ITEM
      POSITION 1
      LENGTH 4
      NAME part
      SOFFS 0.5
      PLAYRATE 1.25 1 2 -1 0 0.0025
      <SOURCE MIDI
        HASDATA 1 960 QN
        POOLEDEVTS {12345678-1234-1234-1234-123456789ABC}
        E 0 b1 40 7f
        E 10 e0 00 50
        E 10 c2 05
        E 10 d0 33
        E 10 a0 3c 22
        <X 10 0
          /wFWZXJzZQ==
        >
        <X 10 0
          /1n9AQ==
        >
        <X 10 0
          8H5/CQH3
        >
        <X 10 0
          /w9UUkFDIGR5bmFtaWMgcHA=
        >
        <X 880 0
          /w9OT1RFIDAgNjAgYXJ0aWN1bGF0aW9uIHN0YWNjYXRv
        >
        E 0 90 3c 60
        Em 0 95 40 01
        E 480 90 43 7f
        E 480 80 3c 21
        Em 0 85 40 40
        E 960 80 43 00
        E 960 b0 7b 00
        IGNTEMPO 1 90 3 4
      >
    >
";

#[test]
fn a_midi_items_notes_and_events_are_written_and_read_back() {
    let first = read(&track(MIDI));
    let content = |project: &ProjectState| MidiItem::from_data(&project.items.all()[0].data).expect("MIDI");
    let part = content(&first);
    assert_eq!(part.notes.len(), 3);
    assert_eq!(part.notes.values().filter(|note| note.muted).count(), 1);
    assert_eq!(part.notes.values().map(|note| note.release).collect::<Vec<_>>(), [0x21, 0x40, 0]);
    let count = |of: fn(&Body) -> bool| part.events.values().filter(|event| of(&event.body)).count();
    assert_eq!(count(|body| matches!(body, Body::Channel { .. })), 5);
    assert_eq!(count(|body| matches!(body, Body::Text { .. })), 1);
    assert_eq!(count(|body| matches!(body, Body::Key { sharps: -3, minor: true })), 1);
    assert_eq!(count(|body| matches!(body, Body::Sysex { .. })), 1);
    assert_eq!(count(|body| matches!(body, Body::Notation { .. })), 1);
    assert_eq!((part.notation.len(), part.length), (1, 3840));
    let second = back(&first);
    assert_eq!(content(&second), part);
    let same = |project: &ProjectState| {
        let item = project.items.all()[0].clone();
        (
            item.ruler,
            item.offset,
            item.rate,
            item.pitch,
            item.data.get(midi_item::POOL).cloned(),
        )
    };
    assert_eq!(same(&second), same(&first));
    assert!(matches!(same(&second).4, Some(KindValue::Text(pool)) if pool.starts_with("{12345678")));
    assert!(matches!(same(&second).0, timebase::Ruler::Own { bpm, .. } if bpm == 90.0));
}

/// A curve between two controllers is written as the messages it passes
/// through, and said; so is a note's own expression.
#[test]
fn what_a_midi_source_has_no_place_for_is_listed() {
    use midi_item::{CurveShape, Event, EventId, Message};
    let volume = |at, value, shape| Event {
        at,
        body: Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 7, value },
            shape,
        },
    };
    let mut part = MidiItem::new();
    part.events.insert(EventId(1), volume(0, 0, CurveShape::Linear));
    part.events.insert(EventId(2), volume(960, 100, CurveShape::Square));
    part.length = 1920;
    let item = part.item(ItemId(1), TrackId(1), 0.0, 2.0);
    let written = write(&ProjectState::from_parts([Track::new(TrackId(1), "Keys")], [item]));
    let said: Vec<_> = written.not_written.iter().map(|entry| &entry.what).collect();
    let detail = What::MidiDetail { expressions: 0, shapes: 1 };
    assert_eq!(said, [&detail]);
    let read = read(&written.text);
    let heard = MidiItem::from_data(&read.items.all()[0].data).expect("MIDI");
    assert!(heard.events.len() > 20, "{}", heard.events.len());
    let half = heard.events.values().find(|event| event.at == 480).expect("half way");
    assert!(
        matches!(
            half.body,
            Body::Channel {
                message: Message::Controller { value: 50, .. },
                ..
            }
        ),
        "{half:?}"
    );
}

#[test]
fn a_video_items_picture_is_written_and_read_back() {
    let video = video_item::VideoItem::new("Media/take 1.mp4");
    let item = Item {
        offset: 2.5,
        ..video.item(ItemId(1), TrackId(1), 3.0, 8.0)
    };
    let project = ProjectState::from_parts([Track::new(TrackId(1), "Camera")], [item.clone()]);
    let read = back(&project).items.all()[0].clone();
    assert_eq!(video_item::VideoItem::of(&read).expect("a video").source, video.source);
    assert_eq!((read.position, read.length, read.offset), (3.0, 8.0, 2.5));
    let faint = video_item::VideoItem { opacity: 0.5, ..video };
    let item = Item {
        data: faint.to_data(),
        ..item
    };
    let written = write(&ProjectState::from_parts([Track::new(TrackId(1), "Camera")], [item]));
    assert_eq!(
        written.not_written.iter().map(|entry| &entry.what).collect::<Vec<_>>(),
        [&What::Picture]
    );
}

#[test]
fn an_item_played_backwards_is_written_as_a_section_turned_round() {
    let item = audio(|item| {
        (item.reversed, item.offset, item.rate) = (true, 1.5, 2.0);
    });
    assert!(item.reversed);
    assert_eq!((item.offset, item.rate, item.length), (1.5, 2.0, 4.0));
}

#[test]
fn stretch_markers_a_group_and_a_bent_fade_are_written() {
    let markers = vec![
        StretchMarker::new(0.0, 0.0),
        StretchMarker {
            slope: 0.25,
            ..StretchMarker::new(1.5, 1.25)
        },
        StretchMarker::new(4.0, 4.0),
    ];
    let bent = item::Fade {
        curve: -0.5,
        ..item::Fade::linear(0.75)
    };
    let item = audio(|item| {
        item.stretch_markers = markers.clone();
        item.group = Some(7);
        (item.fade_in, item.fade_out) = (bent, item::Fade { curve: 0.25, ..bent });
    });
    assert_eq!(item.stretch_markers, markers);
    assert_eq!(item.group, Some(7));
    assert_eq!((item.fade_in.curve, item.fade_out.curve), (-0.5, 0.25));
}

#[test]
fn every_channel_mode_and_a_flipped_polarity_are_written() {
    use audio_item::{AudioItem, ChannelMode};
    for (channels, flipped) in [
        (ChannelMode::Normal, true),
        (ChannelMode::Mono, false),
        (ChannelMode::Left, true),
        (ChannelMode::Right, false),
    ] {
        let plays = AudioItem {
            channels,
            gain: 0.5,
            ..AudioItem::new("Media/a.wav")
        };
        let item = audio(|item| {
            item.data = plays.to_data();
            audio_item::set_inverted(&mut item.data, flipped);
        });
        assert_eq!(AudioItem::from_data(&item.data), Some(plays));
        assert_eq!(audio_item::inverted(&item.data), flipped, "{channels:?}");
    }
}

/// Three takes, the second playing: each keeps its file, its offset, its
/// gain and its marks.
#[test]
fn every_take_of_an_item_is_written_and_read_back() {
    let take = |head: &str, name: &str, offset: f64, file: &str| {
        format!("      {head}NAME \"{name}\"\n      SOFFS {offset}\n      PLAYRATE 1 1 0 -1 0 0.0025\n{file}")
    };
    let wave = |file: &str| format!("      <SOURCE WAVE\n        FILE \"Media/{file}\"\n      >\n");
    let lines = [
        "    <ITEM\n      POSITION 1\n      LENGTH 4\n      VOLPAN 1 0.25 0.5 -1\n".to_owned(),
        take("", "One", 0.5, &format!("      TKM 1 \"late\" 0\n{}", wave("a.wav"))),
        take("TAKE SEL\n      TAKEVOLPAN -0.5 0.75 -1\n      ", "Two", 1.0, &wave("b.wav")),
        take("TAKE\n      ", "Three", 1.5, &wave("c.wav")),
        "    >\n".to_owned(),
    ];
    let first = read(&track(&lines.concat()));
    let item = &first.items.all()[0];
    assert_eq!(item.takes.len(), 2, "two beside the one that plays");
    let second = back(&first);
    assert_eq!(second.items, first.items);
    assert_eq!(second.compings, first.compings);
    let late = |item: &Item| item.takes.iter().flat_map(|take| take.markers.clone()).collect::<Vec<TakeMarker>>();
    assert_eq!(late(&second.items.all()[0]).len(), 1);
}

#[test]
fn groups_and_vcas_are_written_as_reapers_masks() {
    let grouped = "<REAPER_PROJECT 0.1 \"7.0/test\" 0
  TEMPO 120 4 4 0
  <TRACK
    NAME VCA
    GROUP_FLAGS 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 0 0 0 0
  >
  <TRACK
    NAME Kick
    GROUP_FLAGS 1 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 0 0 0
  >
  <TRACK
    NAME Snare
    GROUP_FLAGS 0 1 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 2 0 0
    GROUP_FLAGS_HIGH 0 4
  >
  <TRACK
    NAME Toms
    GROUP_FLAGS_HIGH 4
  >
>
";
    let first = read(grouped);
    assert_eq!(first.groups.all().count(), 3);
    assert_eq!(back(&first).groups, first.groups);
    // A name has no place there.
    let mut named: Vec<_> = first.groups.all().map(|(id, group)| (id, group.clone())).collect();
    named[0].1.name = "Drums".into();
    let mut project = first.clone();
    project.groups = group::Groups::from_parts(named, first.groups.ganging, &first.tracks);
    let said: Vec<What> = write(&project).not_written.into_iter().map(|entry| entry.what).collect();
    assert_eq!(said, [What::Groups { count: 1 }]);
}
