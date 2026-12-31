//! The player, by hand: `process` called block by block with the
//! transport's timeline on its input, every message's frame compared with
//! the frame the test works out itself. No device, thread or sleep.

use crate::{MidiItemPlayer, MidiItemPlayerController, MidiItemPlayerProcessor, schedule};
use item::{Item, ItemId, Song};
use midi::{Midi, MidiEvent};
use midi_item::{Body, Event, EventId, Message, MidiItem, Note, NoteId};
use processor::{Format, Rig};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use time::{Block, SampleRate, Samples};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const MAX: u32 = 1_024;
const FORMAT: Format = Format {
    max_frames: MAX,
    channels: 0,
    events: 64,
};
/// A quarter note, in ticks.
const Q: i64 = 960;

fn on(pitch: u8) -> [u8; 3] {
    MidiEvent::note_on(0, 0, pitch, 100).bytes
}

fn off(pitch: u8) -> [u8; 3] {
    MidiEvent::note_off(0, 0, pitch).bytes
}

/// A MIDI item at `position` for `length` seconds holding `notes`
/// (start, length in ticks, pitch), velocity 100.
fn midi(position: f64, length: f64, notes: &[(i64, i64, u8)]) -> Item {
    let mut content = MidiItem::new();
    for (n, (start, ticks, pitch)) in notes.iter().enumerate() {
        content.notes.insert(NoteId(n as u64), Note::new(*start, *ticks, *pitch, 100));
    }
    content.item(ItemId(1), TrackId(1), position, length)
}

pub fn constant() -> TempoMap {
    TempoMap::constant(120.0, TimeSignature::COMMON)
}

/// The player and the transport it follows, run by hand.
pub struct Player {
    controller: MidiItemPlayerController,
    processor: MidiItemPlayerProcessor,
    rig: Rig,
    /// The timeline position of the next block's first frame.
    at: i64,
    playing: bool,
    block: Block,
    /// What's heard by hand, as the engine's side keeps it.
    asked: crate::by_hand::Asked,
}

impl Player {
    pub fn new(frames: u32) -> Player {
        let (controller, processor) = MidiItemPlayer::pair();
        let rig = Rig::new(&processor, &FORMAT);
        Player {
            controller,
            processor,
            rig,
            at: 0,
            playing: true,
            block: Block::new(0, frames, RATE),
            asked: Default::default(),
        }
    }

    fn hear(&mut self, notes: &[[u8; 3]], frames: u64, afresh: bool) {
        self.asked.hear(notes, frames, afresh);
        self.controller.set_asked(self.asked);
    }

    pub fn follow(&self, items: &[Item], tempo: &TempoMap) {
        let timebases = Timebases::default();
        let items: Vec<&Item> = items.iter().collect();
        self.controller.play(schedule(&items, &Song::new(tempo, &timebases), RATE));
    }

    /// One block with these timeline events (offset, position); the
    /// messages it sent, each on its timeline frame (`None` where the block
    /// was stopped: the frame the playhead stood on).
    fn block_with(&mut self, events: &[(u32, i64)]) -> Vec<(i64, [u8; 3])> {
        self.rig.clear_inputs(self.block.frames);
        let input = self.rig.input::<Timeline>(0).expect("a timeline input");
        for (offset, position) in events {
            assert!(input.push(TimelineEvent {
                offset: *offset,
                position: Samples(*position),
                playing: self.playing,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            }));
        }
        self.rig.run(&mut self.processor, &self.block);
        let out = self.rig.output::<Midi>(0).expect("a MIDI output");
        // Where each frame of the block sits: from the last event at or before it.
        let place = |offset: u32| {
            let (from, position) = events.iter().rev().find(|(at, _)| *at <= offset).copied().unwrap_or((0, self.at));
            if self.playing {
                position + i64::from(offset - from)
            } else {
                position
            }
        };
        let heard = out.iter().map(|event| (place(event.offset), event.bytes)).collect();
        let (last, position) = events.last().copied().unwrap_or((0, self.at));
        self.at = if self.playing {
            position + i64::from(self.block.frames - last)
        } else {
            position
        };
        self.block = self.block.next();
        heard
    }

    /// Blocks until the timeline reaches `until`; every message sent.
    fn run_to(&mut self, until: i64) -> Vec<(i64, [u8; 3])> {
        let mut heard = Vec::new();
        while self.at < until {
            let at = self.at;
            heard.extend(self.block_with(&[(0, at)]));
        }
        heard
    }

    /// The turn of every note-on sent in `blocks` blocks from `from` on.
    pub fn turns_from(&mut self, from: i64, blocks: usize) -> Vec<Option<midi::Turn>> {
        self.at = from;
        let mut turns = Vec::new();
        for _ in 0..blocks {
            let at = self.at;
            self.block_with(&[(0, at)]);
            let out = self.rig.output::<Midi>(0).expect("a MIDI output");
            let ons = out.iter().filter(|event| event.bytes[0] & 0xf0 == 0x90);
            turns.extend(ons.map(|event| event.turn));
        }
        turns
    }

    fn sounding(&self) -> u32 {
        self.controller.sounding()
    }
}

#[test]
fn a_note_at_one_second_lands_on_frame_48000_in_any_block_size() {
    // Beat 2 at 120 bpm is 1.000 s; it lasts a beat, so it ends at 1.5 s.
    let item = midi(0.0, 4.0, &[(2 * Q, Q, 60)]);
    // 32, 64 and 100 put a block boundary exactly on the note; 256 and 1024 don't.
    for frames in [32, 64, 100, 256, 1_000, 1_024] {
        let mut player = Player::new(frames);
        player.follow(std::slice::from_ref(&item), &constant());
        assert_eq!(
            player.run_to(4 * 48_000),
            [(48_000, on(60)), (72_000, off(60))],
            "blocks of {frames}"
        );
        assert_eq!(player.sounding(), 0);
    }
}

#[test]
fn a_tempo_change_inside_the_item_moves_every_note_after_it() {
    // 120 bpm, then 60 from 1 s (beat 2): beats 0, 1, 2 at 0, 0.5, 1 s; beat
    // 3 at 2 s, beat 4 at 3 s. Each note lasts half a beat.
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(1.0, 60.0)]);
    let notes: Vec<(i64, i64, u8)> = (0..5).map(|beat| (beat * Q, Q / 2, 60 + beat as u8)).collect();
    let mut player = Player::new(256);
    player.follow(&[midi(0.0, 4.0, &notes)], &tempo);
    let heard = player.run_to(4 * 48_000);
    let seconds = |s: f64| (s * 48_000.0) as i64;
    let expected: Vec<(i64, [u8; 3])> = [(0.0, 0.25), (0.5, 0.75), (1.0, 1.5), (2.0, 2.5), (3.0, 3.5)]
        .iter()
        .zip(60..)
        .flat_map(|((start, end), pitch)| [(seconds(*start), on(pitch)), (seconds(*end), off(pitch))])
        .collect();
    let mut sorted = expected;
    sorted.sort_by_key(|(frame, _)| *frame);
    assert_eq!(heard, sorted);
}

#[test]
fn the_items_start_offset_and_end_cut_what_plays() {
    // At 0.5 s, 0.25 s into its content, for 1 s. A note at content beat 0 is
    // before the item; one at content beat 1 (0.5 s) plays at 0.75 s; one at
    // content beat 2 (1.25 s) runs past the item's end (1.5 s) and ends
    // with it; one on content beat 2.5 would start on the item's end, and
    // doesn't play.
    let mut item = midi(0.5, 1.0, &[(0, Q, 59), (Q, Q / 4, 60), (2 * Q, 4 * Q, 62), (5 * Q / 2, Q, 63)]);
    item.offset = 0.25;
    let mut player = Player::new(64);
    player.follow(&[item], &constant());
    assert_eq!(
        player.run_to(3 * 48_000),
        [(36_000, on(60)), (42_000, off(60)), (60_000, on(62)), (72_000, off(62)),]
    );
    assert_eq!(player.sounding(), 0, "nothing hangs past the item");
}

#[test]
fn a_looped_item_plays_its_content_again_each_time_round_cut_at_the_loop() {
    // Content two beats (1 s) long; the item lasts 2.5 s, looping it. A note
    // on beat 1.5 lasting a beat is cut at the end of each lap.
    let mut item = midi(0.0, 2.5, &[(0, Q / 2, 60), (3 * Q / 2, Q, 64)]);
    item.loop_source = true;
    item.data.insert("length".into(), item::KindValue::Number((2 * Q) as f64));
    let mut player = Player::new(256);
    player.follow(&[item], &constant());
    let heard = player.run_to(3 * 48_000);
    let mut expected = Vec::new();
    for lap in 0..3_i64 {
        let start = lap * 48_000;
        expected.extend([(start, on(60)), (start + 12_000, off(60))]);
        if lap < 2 {
            expected.extend([(start + 36_000, on(64)), (start + 48_000, off(64))]);
        }
    }
    expected.sort_by_key(|(frame, bytes)| (*frame, bytes[0] & 0xf0 != 0x80));
    assert_eq!(heard, expected);
}

#[test]
fn a_note_repeated_as_another_ends_restarts_and_a_note_shorter_than_a_frame_still_ends() {
    // Two notes of one pitch back to back, then one a tick long at 960 ticks
    // to the quarter: a tick at 120 bpm is half a millisecond, 25 frames.
    let item = midi(0.0, 2.0, &[(0, Q, 60), (Q, Q, 60)]);
    let mut player = Player::new(128);
    player.follow(&[item], &constant());
    assert_eq!(
        player.run_to(2 * 48_000),
        [(0, on(60)), (24_000, off(60)), (24_000, on(60)), (48_000, off(60))]
    );
    let sliver = schedule(
        &[&Item {
            rate: 100.0,
            ..midi(0.0, 1.0, &[(0, 1, 61)])
        }],
        &Song::new(&constant(), &Timebases::default()),
        SampleRate::constant(1_000),
    );
    let frames: Vec<i64> = sliver.events.iter().map(|event| event.frame).collect();
    assert_eq!(frames, [0, 1], "its note-off comes a frame after its note-on, never before");
}

#[test]
fn stopping_ends_every_sounding_note_and_playing_on_starts_them_again_where_they_are() {
    let item = midi(0.0, 4.0, &[(0, 4 * Q, 60), (0, 4 * Q, 64)]);
    let mut player = Player::new(256);
    player.follow(&[item], &constant());
    assert_eq!(player.run_to(24_064), [(0, on(60)), (0, on(64))]);
    assert_eq!(player.sounding(), 2);
    player.playing = false;
    assert_eq!(
        player.block_with(&[(0, 24_064)]),
        [(24_064, off(60)), (24_064, off(64))],
        "on the stop's first frame"
    );
    assert_eq!(player.sounding(), 0);
    player.playing = true;
    assert_eq!(
        player.run_to(4 * 48_000),
        [(24_064, on(60)), (24_064, on(64)), (96_000, off(60)), (96_000, off(64))],
        "chased where play starts, and ended once, at their end"
    );
}

#[test]
fn seeking_and_a_loop_going_round_end_every_sounding_note_on_the_frame_they_jump() {
    let item = midi(0.0, 4.0, &[(0, Q, 60), (2 * Q, Q, 62)]);
    let mut player = Player::new(256);
    player.follow(&[item], &constant());
    assert_eq!(player.run_to(256), [(0, on(60))]);
    // A loop going round on frame 100 of a block, back to 47,950: note 60
    // ends there, and note 62 starts 50 frames later, on 48,000.
    let heard = player.block_with(&[(0, 256), (100, 47_950)]);
    assert_eq!(heard, [(47_950, off(60)), (48_000, on(62))]);
    // A seek, at a block's start, to 10 s: note 62 ends on its first frame.
    assert_eq!(player.block_with(&[(0, 480_000)]), [(480_000, off(62))]);
    assert_eq!(player.sounding(), 0);
}

#[test]
fn muting_or_removing_a_sounding_note_ends_it_and_an_edit_elsewhere_leaves_it_be() {
    let held = midi(0.0, 4.0, &[(0, 4 * Q, 60)]);
    let other = Item {
        id: ItemId(2),
        ..midi(3.0, 1.0, &[(0, Q, 72)])
    };
    let mut player = Player::new(256);
    player.follow(std::slice::from_ref(&held), &constant());
    assert_eq!(player.run_to(512), [(0, on(60))]);
    // An item added somewhere else: the note carries on.
    player.follow(&[held.clone(), other.clone()], &constant());
    assert_eq!(player.run_to(1_024), []);
    assert_eq!(player.sounding(), 1);
    // The note's item muted: it ends on the next block's first frame.
    let muted = Item {
        muted: true,
        ..held.clone()
    };
    player.follow(&[muted, other.clone()], &constant());
    assert_eq!(player.block_with(&[(0, 1_024)]), [(1_024, off(60))]);
    // Unmuted again: no chasing, so it waits for its next start (none), and
    // never ends twice.
    player.follow(&[held, other], &constant());
    assert_eq!(player.run_to(4 * 48_000), [(144_000, on(72)), (168_000, off(72))]);
    assert_eq!(player.sounding(), 0);
}

#[test]
fn channel_messages_come_before_a_note_on_on_the_same_frame_and_what_doesnt_fit_isnt_sent() {
    let mut content = MidiItem::new();
    content.notes.insert(
        NoteId(1),
        Note {
            channel: 3,
            ..Note::new(Q, Q, 60, 90)
        },
    );
    content.notes.insert(
        NoteId(2),
        Note {
            muted: true,
            ..Note::new(0, Q, 61, 90)
        },
    );
    let events = [
        (Q, Message::Program { program: 5 }),
        (Q, Message::Controller { controller: 7, value: 100 }),
        (0, Message::PitchBend { value: -8192 }),
        (0, Message::PitchBend { value: 8191 }),
        (Q / 2, Message::ChannelPressure { pressure: 40 }),
        (Q / 2, Message::PolyPressure { note: 60, pressure: 41 }),
    ];
    for (n, (at, message)) in events.into_iter().enumerate() {
        let body = Body::Channel {
            channel: 3,
            message,
            shape: Default::default(),
        };
        content.events.insert(EventId(n as u64), Event { at, body });
    }
    content.events.insert(
        EventId(9),
        Event {
            at: 0,
            body: Body::Sysex {
                bytes: vec![0xf0, 0x7e, 0xf7],
            },
        },
    );
    let item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    let played = schedule(&[&item], &Song::new(&constant(), &Timebases::default()), RATE);
    let sent: Vec<(i64, [u8; 3])> = played.events.iter().map(|event| (event.frame, event.bytes)).collect();
    assert_eq!(
        sent,
        [
            (0, [0xe3, 0x00, 0x00]),
            (0, [0xe3, 0x7f, 0x7f]),
            (12_000, [0xd3, 40, 0]),
            (12_000, [0xa3, 60, 41]),
            (24_000, [0xc3, 5, 0]),
            (24_000, [0xb3, 7, 100]),
            (24_000, [0x93, 60, 90]),
            (48_000, [0x83, 60, 0]),
        ],
        "the muted note and the sysex aren't sent"
    );
}

#[test]
fn a_muted_item_plays_nothing_and_nothing_plays_while_stopped() {
    let item = Item {
        muted: true,
        ..midi(0.0, 1.0, &[(0, Q, 60)])
    };
    let played = schedule(&[&item], &Song::new(&constant(), &Timebases::default()), RATE);
    assert!(played.events.is_empty());
    let mut player = Player::new(256);
    player.follow(&[midi(0.0, 1.0, &[(0, Q, 60)])], &constant());
    player.playing = false;
    assert_eq!(player.block_with(&[(0, 0)]), []);
}

#[test]
fn a_seek_into_a_note_starts_it_on_the_seeks_first_frame_at_its_own_velocity() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 2 * Q, 60, 77));
    content.notes.insert(NoteId(2), Note::new(Q, Q / 2, 64, 100));
    content.notes.insert(NoteId(3), Note::new(3 * Q, Q, 67, 100));
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let mut player = Player::new(256);
    player.follow(&[item], &constant());
    // Into the middle of the first note (0 to 1 s), past the second (0.5 to
    // 0.75 s): only the first starts, on the seek's frame, at velocity 77.
    let mut heard = player.block_with(&[(0, 40_000)]);
    player.at = 40_000 + 256;
    heard.extend(player.run_to(2 * 48_000));
    assert_eq!(
        heard,
        [
            (40_000, MidiEvent::note_on(0, 0, 60, 77).bytes),
            (48_000, off(60)),
            (72_000, on(67)),
            (96_000, off(67)),
        ]
    );
    // A loop going round into the middle of the last note starts it too.
    let heard = player.block_with(&[(0, 96_000), (10, 80_000)]);
    assert_eq!(heard, [(80_000, on(67))], "chased on the frame the loop lands");
}

/// Stopped, or sought away, with the pedal down: it's lifted, so nothing it
/// held rings on. One already up is left alone.
#[test]
fn a_pedal_down_is_lifted_by_a_stop_and_by_a_seek() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, Q / 4, 60, 90));
    for (n, (at, value)) in [(0, 127), (4 * Q, 0)].into_iter().enumerate() {
        let body = Body::Channel {
            channel: 2,
            message: Message::Controller { controller: 64, value },
            shape: Default::default(),
        };
        content.events.insert(EventId(n as u64), Event { at, body });
    }
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let mut player = Player::new(512);
    player.follow(&[item], &constant());
    let lifts = |sent: &[(i64, [u8; 3])]| sent.iter().filter(|(_, bytes)| *bytes == [0xb2, 64, 0]).count();
    assert_eq!(lifts(&player.run_to(48_000)), 0, "held");
    assert_eq!(
        lifts(&player.block_with(&[(0, 3 * 48_000)])),
        1,
        "sought past the part that lifts it"
    );
    assert_eq!(lifts(&player.block_with(&[(0, 0)])), 0, "nothing down to lift");
    assert_eq!(lifts(&player.block_with(&[(0, 3 * 48_000)])), 1);
}

/// An item of one short note and these channel messages (tick, message).
fn told(position: f64, length: f64, messages: &[(i64, Message)]) -> Item {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, Q / 4, 60, 90));
    for (n, (at, message)) in messages.iter().enumerate() {
        let body = Body::Channel {
            channel: 0,
            message: *message,
            shape: Default::default(),
        };
        content.events.insert(EventId(n as u64), Event { at: *at, body });
    }
    content.item(ItemId(1), TrackId(1), position, length)
}

fn pedal(value: u8) -> Message {
    Message::Controller { controller: 64, value }
}

/// A controller drawn as a line is heard as one: every value on the way,
/// each on its frame, and what a key's pressure and a note's own bend are.
#[test]
fn a_drawn_curve_is_heard_all_the_way_along() {
    let mut content = MidiItem::new();
    let point = |at, value| Event {
        at,
        body: Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value },
            shape: midi_item::CurveShape::Linear,
        },
    };
    content.events.insert(EventId(1), point(0, 0));
    content.events.insert(EventId(2), point(Q, 8));
    let pressed = Body::Channel {
        channel: 0,
        message: Message::PolyPressure { note: 60, pressure: 90 },
        shape: Default::default(),
    };
    content.events.insert(EventId(3), Event { at: Q / 2, body: pressed });
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let mut player = Player::new(512);
    player.follow(&[item], &constant());
    let sent = player.run_to(48_000);
    let mut values: Vec<u8> = sent
        .iter()
        .filter(|(_, bytes)| bytes[..2] == [0xb0, 1])
        .map(|(_, bytes)| bytes[2])
        .collect();
    // The line rounds to 8 just before the point at its end says it.
    values.dedup();
    assert_eq!(values, (0..=8).collect::<Vec<u8>>());
    let half = sent.iter().find(|(_, bytes)| bytes[2] == 4 && bytes[0] == 0xb0).expect("halfway").0;
    assert!((half - 48_000 / 4).abs() < 48_000 / 16, "about halfway along: {half}");
    assert!(sent.iter().any(|(_, bytes)| *bytes == [0xa0, 60, 90]), "a key's pressure");
}

/// An item trimmed before its pedal comes up: what plays after it on the
/// same instrument doesn't ring on for the rest of the song.
#[test]
fn a_pedal_left_down_is_lifted_where_its_item_ends_or_is_muted() {
    let lifted = [0xb0, 64, 0];
    let lifts = |sent: Vec<(i64, [u8; 3])>| {
        sent.into_iter()
            .filter(|(_, bytes)| *bytes == lifted)
            .map(|(at, _)| at)
            .collect::<Vec<_>>()
    };
    let item = told(0.0, 1.0, &[(0, pedal(127)), (3 * Q, pedal(0))]);
    let mut player = Player::new(512);
    player.follow(std::slice::from_ref(&item), &constant());
    assert_eq!(lifts(player.run_to(96_000)), [48_000]);
    // Cut in two there, the pedal goes on into the second.
    let second = Item {
        id: ItemId(2),
        ..told(1.0, 1.0, &[(Q, pedal(0))])
    };
    let mut player = Player::new(512);
    player.follow(&[item.clone(), second], &constant());
    assert_eq!(lifts(player.run_to(96_000)), [72_000]);
    // One after it that never moves it: where that ends.
    let second = Item {
        id: ItemId(2),
        ..told(1.0, 0.5, &[])
    };
    let mut player = Player::new(512);
    player.follow(&[item.clone(), second], &constant());
    assert_eq!(lifts(player.run_to(96_000)), [72_000]);
    // Played from where it's down.
    let mut player = Player::new(512);
    player.follow(std::slice::from_ref(&item), &constant());
    let sent = player.block_with(&[(0, 24_000)]);
    assert_eq!(sent, [(24_000, [0xb0, 64, 127])]);
    // Muted with it down.
    let mut player = Player::new(512);
    player.follow(std::slice::from_ref(&item), &constant());
    assert_eq!(lifts(player.run_to(512)), Vec::<i64>::new());
    player.follow(std::slice::from_ref(&item), &constant());
    assert_eq!(lifts(player.run_to(1_024)), Vec::<i64>::new(), "an edit elsewhere leaves it");
    player.follow(&[Item { muted: true, ..item }], &constant());
    assert_eq!(lifts(player.run_to(1_536)), [1_024]);
}

/// Stopped or sent elsewhere in the middle of a bend, the instrument was out
/// of tune until the next one.
#[test]
fn a_bend_is_as_it_is_where_the_playhead_goes() {
    let bend = |value| Message::PitchBend { value };
    let item = told(0.0, 4.0, &[(0, bend(100)), (2 * Q, bend(-8_192)), (4 * Q, bend(0))]);
    let bends = |sent: Vec<(i64, [u8; 3])>| {
        sent.into_iter()
            .filter(|(_, bytes)| bytes[0] == 0xe0)
            .map(|(_, bytes)| (u16::from(bytes[2]) << 7 | u16::from(bytes[1])).cast_signed() - 8_192)
            .collect::<Vec<_>>()
    };
    let mut player = Player::new(512);
    player.follow(&[item], &constant());
    assert_eq!(bends(player.run_to(48_512)), [100, -8_192]);
    assert_eq!(bends(player.block_with(&[(0, 24_000)])), [100], "back to where it was less");
    assert_eq!(bends(player.block_with(&[(0, 120_000)])), [0], "past it");
    assert_eq!(bends(player.block_with(&[(0, 50_000)])), [-8_192]);
    player.playing = false;
    assert_eq!(bends(player.block_with(&[(0, 50_512)])), [0], "stopped");
    assert_eq!(bends(player.block_with(&[(0, 50_512)])), Vec::<i16>::new());
    player.playing = true;
    assert_eq!(bends(player.block_with(&[(0, 50_512)])), [-8_192], "and played on");
    player.follow(&[], &constant());
    let at = player.at;
    assert_eq!(bends(player.block_with(&[(0, at)])), [0], "taken away");
}

/// The patch a part is on is told before it plays, from wherever it does.
#[test]
fn the_patch_at_a_place_is_known_before_it_plays() {
    let program = |program| Message::Program { program };
    let bank = |controller, value| Message::Controller { controller, value };
    let item = told(
        0.0,
        4.0,
        &[(0, bank(0, 1)), (0, program(5)), (4 * Q, bank(32, 2)), (4 * Q, program(7))],
    );
    let schedule = schedule(&[&item], &Song::new(&constant(), &Timebases::default()), RATE);
    let at = |frame| schedule.patches(frame).collect::<Vec<_>>();
    assert_eq!(at(0), [(0, [Some(1), None], 5)], "with what's said on that frame");
    assert_eq!(at(95_999), at(0));
    assert_eq!(at(96_000), [(0, [Some(1), Some(2)], 7)]);
    assert!(crate::Schedule::default().patches(0).next().is_none());
}

/// Played from its chorus, or sent there, a part has the patch and the levels
/// it has by then, not those of wherever the instrument was.
#[test]
fn a_patch_is_the_one_it_has_where_the_playhead_goes() {
    let level = |controller, value| Message::Controller { controller, value };
    let program = |program| Message::Program { program };
    let item = told(
        0.0,
        4.0,
        &[
            (0, program(5)),
            (0, level(0, 1)),
            (0, level(11, 40)),
            (0, level(121, 0)),
            (2 * Q, level(11, 90)),
            (4 * Q, program(7)),
            (6 * Q, level(0, 2)),
            (6 * Q, program(7)),
        ],
    );
    let said = |sent: Vec<(i64, [u8; 3])>| {
        sent.into_iter()
            .map(|(_, bytes)| bytes)
            .filter(|bytes| matches!(bytes[0], 0xb0 | 0xc0))
            .collect::<Vec<_>>()
    };
    let (bank, five, seven) = ([0xb0, 0, 1], [0xc0, 5, 0], [0xc0, 7, 0]);
    let mut player = Player::new(512);
    player.follow(&[item], &constant());
    assert_eq!(said(player.block_with(&[(0, 60_000)])), [bank, [0xb0, 11, 90], five]);
    assert_eq!(said(player.block_with(&[(0, 60_000)])), Vec::<[u8; 3]>::new(), "it has them");
    assert_eq!(said(player.block_with(&[(0, 120_000)])), [seven], "only what's otherwise there");
    let other_bank = said(player.block_with(&[(0, 150_000)]));
    assert_eq!(other_bank, [[0xb0, 0, 2], seven], "one number in another bank");
    assert_eq!(said(player.block_with(&[(0, 24_000)])), [bank, [0xb0, 11, 40], five]);
    player.playing = false;
    assert_eq!(said(player.block_with(&[(0, 24_512)])), Vec::<[u8; 3]>::new());
    player.playing = true;
    assert_eq!(
        said(player.block_with(&[(0, 24_512)])),
        [bank, [0xb0, 11, 40], five],
        "started again"
    );
}

/// More than a block has room for beside the notes goes in the next ones.
#[test]
fn a_patch_is_caught_up_over_blocks_with_room_for_the_notes() {
    let levels: Vec<(i64, Message)> = (40..60)
        .chain(70..90)
        .map(|controller| (0, Message::Controller { controller, value: 1 }))
        .collect();
    let item = told(0.0, 4.0, &levels);
    let long = Item {
        id: ItemId(2),
        ..midi(0.0, 4.0, &[(0, 8 * Q, 72)])
    };
    let mut player = Player::new(512);
    player.follow(&[item, long], &constant());
    let first = player.block_with(&[(0, 48_000)]);
    assert_eq!(first.len(), 33);
    assert_eq!(first[32].1, on(72), "the note is heard at once");
    let at = player.at;
    assert_eq!(player.block_with(&[(0, at)]).len(), 8);
    let at = player.at;
    assert_eq!(player.block_with(&[(0, at)]).len(), 0);
}

#[test]
fn a_generated_tone_starts_on_the_first_frame_at_or_after_the_beat() {
    let mut notes = midi(0.0, 2.0, &[(Q, Q, 81)]);
    for (tone, bpm, frame) in [
        (false, 140.0, 20571),
        (true, 140.0, 20572),
        (true, 60.0 * 48000.0 / 24000.023, 24000),
        (true, 60.0 * 48000.0 / 24000.025, 24001),
    ] {
        let tempo = TempoMap::from_points(bpm, TimeSignature::COMMON, []);
        notes.data.insert(midi_item::ON_OR_AFTER_BEAT.into(), item::KindValue::Flag(tone));
        let mut player = Player::new(256);
        player.follow(std::slice::from_ref(&notes), &tempo);
        assert_eq!(player.run_to(48_000)[0], (frame, on(81)));
    }
}

// ── heard by hand (#850) ────────────────────────────────────────────────

/// A stopped player with nothing in its song.
fn stopped() -> Player {
    let mut player = Player::new(256);
    player.playing = false;
    player.follow(&[], &constant());
    player
}

fn sent(player: &mut Player) -> Vec<[u8; 3]> {
    let at = player.at;
    player.block_with(&[(0, at)]).into_iter().map(|(_, bytes)| bytes).collect()
}

#[test]
fn a_note_heard_by_hand_sounds_until_its_left_out_and_never_twice() {
    let mut player = stopped();
    player.hear(&[[60, 100, 0]], 480_000, false);
    assert_eq!(sent(&mut player), [on(60)]);
    // Said again: it carries on. A second one joins it.
    player.hear(&[[60, 100, 0], [64, 100, 0]], 480_000, false);
    assert_eq!(sent(&mut player), [on(64)]);
    player.hear(&[[64, 100, 0]], 480_000, false);
    assert_eq!(sent(&mut player), [off(60)]);
    player.hear(&[], 480_000, false);
    assert_eq!(sent(&mut player), [off(64)]);
    assert_eq!(sent(&mut player), Vec::<[u8; 3]>::new());
}

#[test]
fn a_note_heard_by_hand_ends_by_itself() {
    let mut player = stopped();
    player.hear(&[[60, 100, 0]], 1_000, true);
    let mut all = Vec::new();
    for _ in 0..8 {
        all.extend(sent(&mut player));
    }
    assert_eq!(all, [on(60), off(60)], "after its time, whoever asked is gone");
    // Struck again while it sounds: again from its start.
    player.hear(&[[60, 100, 0]], 100_000, true);
    assert_eq!(sent(&mut player), [on(60)]);
    player.hear(&[[60, 100, 0]], 1_000, true);
    assert_eq!(sent(&mut player), [off(60), on(60)]);
}

#[test]
fn a_stop_and_a_seek_leave_a_note_heard_by_hand_with_its_end() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 4 * Q, 60, 100));
    let item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let mut player = Player::new(256);
    player.follow(&[item], &constant());
    let mut all = sent(&mut player);
    player.hear(&[[72, 100, 0]], 480_000, false);
    all.extend(sent(&mut player));
    player.playing = false;
    all.extend(sent(&mut player));
    player.at = 48_000;
    player.playing = true;
    all.extend(sent(&mut player));
    player.playing = false;
    player.hear(&[], 480_000, false);
    for _ in 0..3 {
        all.extend(sent(&mut player));
    }
    for key in [60, 72] {
        let ons = all.iter().filter(|bytes| **bytes == on(key)).count();
        let offs = all.iter().filter(|bytes| **bytes == off(key)).count();
        assert_eq!((ons, ons), (ons, offs), "each {key} that starts ends: {all:?}");
        assert!(ons > 0, "{key} sounded");
    }
}

#[test]
fn what_isnt_chased_isnt_sent_where_playing_starts() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 4 * Q, 60, 100));
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 4.0);
    let mut heard = |chase: midi_item::Chase| {
        chase.write_into(&mut item.data);
        let mut player = Player::new(256);
        player.follow(std::slice::from_ref(&item), &constant());
        player.block_with(&[(0, 40_000)])
    };
    assert_eq!(heard(midi_item::Chase::default()), [(40_000, on(60))]);
    let silent = midi_item::Chase {
        notes: false,
        ..midi_item::Chase::default()
    };
    assert_eq!(heard(silent), [], "a held note starts only from its own start");
}
