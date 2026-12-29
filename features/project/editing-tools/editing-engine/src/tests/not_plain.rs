//! Recordings that aren't one file played straight: looped, one side of a
//! stereo file, pasted together from copies.

use std::{collections::BTreeMap, f64::consts::TAU};

use audio_item::{AudioItem, ChannelMode};
use comping::LaneId;
use editing::{ClassLabel, EditGroup, EditGroupId, EditLanes, Event, EventId, GroupTrack, Preset, Song, playing::Playing};
use item::{Item, ItemId, Items};
use track::{Track, TrackId, Tracks};

use super::support::{Memory, RATE};
use crate::{audio, detect::recorded_at, reinforcement};

const TRACK: TrackId = TrackId(1);
const SOURCE: LaneId = LaneId(1);
const EDIT: LaneId = LaneId(2);

fn loudest(heard: &audio::Heard, (from, to): (f64, f64)) -> f32 {
    let at = |t: f64| (t * heard.rate) as usize;
    heard.samples[at(from)..at(to)].iter().fold(0.0, |most, x| most.max(x.abs()))
}

#[test]
fn a_looped_recording_is_heard_in_every_pass() {
    let mut click = vec![0.0; 2 * RATE as usize];
    click[RATE as usize / 2] = 0.8;
    let item = Item {
        loop_source: true,
        ..AudioItem::new("click.wav").item(ItemId(1), TRACK, 0.0, 7.0)
    };
    let heard = audio::hear(&Memory::with([("click.wav", click)]), &[item], (0.0, 7.0)).expect("heard");
    for pass in 0..4 {
        let at = f64::from(pass) * 2.0;
        assert!(loudest(&heard, (at + 0.49, at + 0.51)) > 0.7, "pass {pass}");
        assert!(loudest(&heard, (at, at + 0.4)) < 0.1, "pass {pass}");
    }
}

#[test]
fn one_side_of_a_file_is_heard_alone() {
    let tone = |hz: f64, level: f64| -> Vec<f32> {
        let sample = |n: u32| (level * (TAU * hz * f64::from(n) / f64::from(RATE)).sin()) as f32;
        (0..RATE).map(sample).collect()
    };
    let media = Memory::with_channels([("kit.wav", vec![tone(100.0, 0.8), tone(100.0, 0.2)])]);
    let as_heard = |channels| {
        let audio = AudioItem {
            channels,
            ..AudioItem::new("kit.wav")
        };
        let heard = audio::hear(&media, &[audio.item(ItemId(1), TRACK, 0.0, 1.0)], (0.0, 1.0)).expect("heard");
        loudest(&heard, (0.0, 1.0))
    };
    for (channels, level) in [(ChannelMode::Left, 0.8), (ChannelMode::Right, 0.2), (ChannelMode::Normal, 0.5)] {
        assert!((as_heard(channels) - level).abs() < 0.01, "{channels:?}: {}", as_heard(channels));
    }
}

/// Four seconds of a shaker pasted four times, cut at every second; the
/// piece from 8 to 9 s taken out of the edit.
fn pasted() -> (Song, EditGroup) {
    let on = |id: u64, lane, at: f64, length, offset| Item {
        lane: Some(lane),
        offset,
        ..AudioItem::new("shaker.wav").item(ItemId(id), TRACK, at, length)
    };
    let source = (0..4_u32).map(|n| on(1 + u64::from(n), SOURCE, f64::from(n) * 4.0, 4.0, 0.0));
    let edit = (0..16_u32)
        .filter(|n| *n != 8)
        .map(|n| on(10 + u64::from(n), EDIT, f64::from(n), 1.0, f64::from(n % 4)));
    let song = Song {
        tracks: Tracks::from_tracks([Track::new(TRACK, "Shaker")]),
        items: Items::from_items(source.chain(edit)),
        ..Song::default()
    };
    let mut group = EditGroup::new(EditGroupId(1), "Shaker", Preset::plain());
    let mut member = GroupTrack::new(TRACK, [ClassLabel::new("A")]);
    member.lanes = Some(EditLanes {
        source: SOURCE,
        edit: EDIT,
    });
    group.tracks = vec![member];
    (song, group)
}

#[test]
fn a_stroke_taken_out_of_one_copy_isnt_played_by_another() {
    let (song, group) = pasted();
    let playing = Playing::of(&song, &group);
    let plays = |at| playing.plays(&Event::new(EventId::new("e"), ClassLabel::new("A"), at));
    assert_eq!(plays(8.5), None);
    for at in [0.5, 4.5, 12.5] {
        assert!(plays(at).is_some_and(|t| (t - at).abs() < 1e-9), "{at}: {:?}", plays(at));
    }
}

/// A bar copied to before it: what its stroke was called it is still called,
/// and the copy's is a new one. An instrument picks its recording by that.
#[test]
fn a_copy_put_before_a_stroke_leaves_it_the_note_it_was() {
    let (_, mut group) = pasted();
    let class = ClassLabel::new("A");
    group.note_map.insert(class.clone(), 70);
    let mut stroke = Event::new(EventId::new("e"), class, 12.5);
    stroke.peak_db = -10.0;
    group.events = vec![stroke];
    // Sixteen seconds played straight, cut at every one; the ninth is `ninth`.
    let notes = |ninth: u32| -> Vec<(f64, u64)> {
        let on = |id: u32, lane, at: u32, length: u32, offset: u32| Item {
            lane: Some(lane),
            offset: offset.into(),
            ..AudioItem::new("shaker.wav").item(ItemId(id.into()), TRACK, at.into(), length.into())
        };
        let edit = (0..16).map(|n| on(10 + n, EDIT, n, 1, if n == 8 { ninth } else { n }));
        let items = Items::from_items([on(1, SOURCE, 0, 16, 0)].into_iter().chain(edit));
        let strikes = reinforcement::for_player(&items, &group, TrackId(9), &BTreeMap::new());
        let id = |item: &Item| midi_item::MidiItem::of(item)?.notes.keys().next().map(|id| id.0);
        strikes.iter().map(|item| (item.position, id(item).expect("a note"))).collect()
    };
    let alone = notes(8);
    assert_eq!(alone.len(), 1, "{alone:?}");
    let copied = notes(12);
    assert_eq!(copied.len(), 2, "{copied:?}");
    assert!((copied[0].0 - 8.5).abs() < 1e-6 && copied[0].1 != alone[0].1, "{copied:?}");
    assert_eq!(copied[1], alone[0]);
}

#[test]
fn what_plays_in_a_later_copy_was_recorded_there() {
    let (song, group) = pasted();
    let at = recorded_at(&song, &group, &ClassLabel::new("A"), 12.5);
    assert!((at - 12.5).abs() < 1e-9, "{at}");
}
