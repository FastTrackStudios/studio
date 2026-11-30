//! The player, by hand: `process` called block by block with the
//! transport's timeline on its input, frames compared with what the test
//! works out itself. No device, thread or sleep.

use std::sync::Arc;

use audio::Audio;
use audio_item::{AudioItem, ChannelMode};
use audio_item_player::{AudioItemPlayer, AudioItemPlayerController, AudioItemPlayerProcessor, Clip, clip};
use item::{Fade, Item, ItemAction, ItemId, Items};
use media::Decoded;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const BLOCK: u32 = 64;
const FORMAT: Format = Format {
    max_frames: BLOCK,
    channels: 2,
    events: 8,
};

/// A media of `frames` frames where frame `n` is `n / 1000` on the left and
/// minus that on the right, so every frame says where it came from.
fn ramp(frames: usize) -> Arc<Decoded> {
    let left: Vec<f32> = (0..frames).map(|n| n as f32 / 1_000.0).collect();
    let right = left.iter().map(|sample| -sample).collect();
    Arc::new(Decoded::new(48_000, 48_000, vec![left, right]))
}

fn audio(id: u64, position: f64, length: f64) -> Item {
    AudioItem::new("ramp.wav").item(ItemId(id), TrackId(1), position, length)
}

fn clips(items: &[Item], media: &Arc<Decoded>) -> Vec<Clip> {
    items.iter().filter_map(|item| clip(item, RATE, |_| Some(media.clone()))).collect()
}

struct Player {
    controller: AudioItemPlayerController,
    processor: AudioItemPlayerProcessor,
    rig: Rig,
    /// The timeline position of the next block's first frame.
    at: i64,
    playing: bool,
}

impl Player {
    fn new() -> Player {
        let (controller, processor) = AudioItemPlayer::pair();
        let rig = Rig::new(&processor, &FORMAT);
        Player {
            controller,
            processor,
            rig,
            at: 0,
            playing: true,
        }
    }

    /// Run blocks for `frames` frames; the left and right channels.
    fn run(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let mut block = Block::new(self.at as u64, BLOCK, RATE);
        while left.len() < frames {
            self.rig.clear_inputs(BLOCK);
            let event = TimelineEvent {
                offset: 0,
                position: Samples(self.at),
                playing: self.playing,
                bpm: 120.0,
                metronome: false,
            };
            assert!(self.rig.input::<Timeline>(0).expect("a timeline input").push(event));
            self.rig.run(&mut self.processor, &block);
            let out = self.rig.output::<Audio>(0).expect("an audio output");
            left.extend_from_slice(&out.channel(0)[..BLOCK as usize]);
            right.extend_from_slice(&out.channel(1)[..BLOCK as usize]);
            if self.playing {
                self.at += i64::from(BLOCK);
            }
            block = block.next();
        }
        left.truncate(frames);
        right.truncate(frames);
        (left, right)
    }
}

#[test]
fn an_item_plays_from_its_first_frame_to_its_last() {
    let media = ramp(48_000);
    let mut player = Player::new();
    // 100 frames from frame 1,000 (neither is a block boundary): 1000 / 48000 s.
    player
        .controller
        .play(clips(&[audio(1, 1_000.0 / 48_000.0, 100.0 / 48_000.0)], &media));
    let (left, right) = player.run(2_000);
    for (n, (left, right)) in left.iter().zip(&right).enumerate() {
        let expected = if (1_000..1_100).contains(&n) {
            (n - 1_000) as f32 / 1_000.0
        } else {
            0.0
        };
        assert_eq!((*left, *right), (expected, -expected), "frame {n}");
    }
}

#[test]
fn offset_gain_and_fades_land_on_the_frames_worked_out_by_hand() {
    let media = ramp(48_000);
    let mut player = Player::new();
    // At frame 480 for 960 frames, 240 frames into its media, gain 0.5,
    // fading in over 96 frames and out over 192.
    let mut item = audio(1, 0.01, 0.02);
    item.offset = 0.005;
    (item.fade_in, item.fade_out) = (Fade::linear(0.002), Fade::linear(0.004));
    item.data = AudioItem {
        gain: 0.5,
        ..AudioItem::new("ramp.wav")
    }
    .to_data();
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(2_000);
    for (n, sample) in left.iter().enumerate() {
        let expected = if (480..1_440).contains(&n) {
            let k = (n - 480) as f64;
            let mut level = 0.5;
            if k < 96.0 {
                level *= k / 96.0;
            }
            if 960.0 - k < 192.0 {
                level *= (960.0 - k) / 192.0;
            }
            (240 + n - 480) as f32 / 1_000.0 * level as f32
        } else {
            0.0
        };
        assert_eq!(*sample, expected, "frame {n}");
    }
}

#[test]
fn each_channel_mode_puts_the_right_channels_on_each_side() {
    let media = ramp(1_000);
    let frame = |channels| {
        let mut player = Player::new();
        let mut item = audio(1, 0.0, 0.01);
        item.data = AudioItem {
            channels,
            ..AudioItem::new("ramp.wav")
        }
        .to_data();
        player.controller.play(clips(&[item], &media));
        let (left, right) = player.run(64);
        (left[10], right[10])
    };
    assert_eq!(frame(ChannelMode::Normal), (0.01, -0.01));
    assert_eq!(frame(ChannelMode::Left), (0.01, 0.01));
    assert_eq!(frame(ChannelMode::Right), (-0.01, -0.01));
    assert_eq!(frame(ChannelMode::Mono), (0.0, 0.0));
}

#[test]
fn a_stopped_transport_is_silent_and_playing_from_inside_an_item_starts_there() {
    let media = ramp(48_000);
    let mut player = Player::new();
    player.controller.play(clips(&[audio(1, 0.0, 1.0)], &media));
    player.playing = false;
    assert!(player.run(256).0.iter().all(|sample| *sample == 0.0));
    (player.at, player.playing) = (24_000, true);
    assert_eq!(player.run(1).0, [24.0], "the frame half a second in");
}

#[test]
fn muted_items_items_at_another_rate_and_past_the_media_are_silent() {
    let media = ramp(100);
    let mut muted = audio(1, 0.0, 0.01);
    muted.muted = true;
    let mut faster = audio(2, 0.0, 0.01);
    faster.rate = 2.0;
    assert!(clips(&[muted, faster], &media).is_empty());
    let mut player = Player::new();
    player.controller.play(clips(&[audio(3, 0.0, 0.01)], &media)); // 480 frames of a 100-frame media
    let (left, _) = player.run(480);
    assert_eq!(left[99], 0.099);
    assert!(left[100..].iter().all(|sample| *sample == 0.0));
}

#[test]
fn it_follows_the_document_while_playing_from_the_next_block() {
    let media = ramp(48_000);
    let mut player = Player::new();
    player.controller.play(clips(&[audio(1, 0.0, 1.0)], &media));
    let (before, _) = player.run(640);
    assert_eq!(before[639], 0.639);
    // Moved to start at frame 640 between blocks: the next block plays it from its start.
    player.controller.play(clips(&[audio(1, 640.0 / 48_000.0, 1.0)], &media));
    let (after, _) = player.run(64);
    assert_eq!(after[..3], [0.0, 0.001, 0.002]);
    player.controller.play([]);
    assert!(player.run(64).0.iter().all(|sample| *sample == 0.0), "removed");
}

/// The parity check for `items/shared`: split a 4 s item with fades at
/// 1.5 s, and the two parts play exactly what the one did.
#[test]
fn a_split_item_plays_exactly_what_it_played_whole() {
    let media = ramp(4 * 48_000);
    let mut whole = audio(1, 1.0, 4.0);
    (whole.fade_in, whole.fade_out, whole.offset) = (Fade::linear(0.5), Fade::linear(0.75), 0.0);
    let split = Items::from_items([whole.clone()])
        .apply(&ItemAction::SplitItem {
            id: ItemId(1),
            at: 2.5,
            new_id: ItemId(2),
        })
        .unwrap();
    let render = |items: &[Item]| {
        let mut player = Player::new();
        player.controller.play(clips(items, &media));
        player.run(6 * 48_000)
    };
    let (one, two) = (render(&[whole]), render(split.all()));
    assert_eq!(one, two, "they null: not a sample differs");
    assert!(one.0[48_000 + 30_000] != 0.0, "and it played something");
}

/// Its declared latency (none) is its measured one: an impulse in the
/// media comes out on the frame the item puts it.
#[test]
fn its_latency_is_what_it_declares() {
    let mut impulse = vec![0.0; 100];
    impulse[10] = 1.0;
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![impulse]));
    let mut player = Player::new();
    player.controller.play(clips(&[audio(1, 0.01, 0.01)], &media));
    let (left, _) = player.run(1_000);
    let measured = left.iter().position(|sample| *sample == 1.0).expect("the impulse came out") - 480 - 10;
    assert_eq!(measured as u32, processor::Processor::latency(&player.processor));
}
