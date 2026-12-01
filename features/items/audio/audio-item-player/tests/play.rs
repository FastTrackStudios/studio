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
fn muted_items_and_past_the_media_are_silent_and_another_rate_plays() {
    let media = ramp(100);
    let mut muted = audio(1, 0.0, 0.01);
    muted.muted = true;
    assert!(clips(&[muted], &media).is_empty());
    let mut faster = audio(2, 0.0, 0.01);
    faster.rate = 2.0;
    assert_eq!(clips(&[faster], &media).len(), 1, "a rate other than 1 plays now (see warped.rs)");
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

/// An item `frames` long at frame 0 at `rate`, its pitch not kept (tape).
fn varispeed(id: u64, frames: f64, rate: f64) -> Item {
    let mut item = audio(id, 0.0, frames / 48_000.0);
    (item.rate, item.preserve_pitch) = (rate, false);
    item
}

#[test]
fn twice_as_fast_plays_every_other_frame_exactly() {
    // Rate 2, pitch not kept: item frame k plays media frame 2k.
    let media = ramp(48_000);
    let mut player = Player::new();
    player.controller.play(clips(&[varispeed(1, 480.0, 2.0)], &media));
    let (left, right) = player.run(600);
    for k in 0..480 {
        let expected = (2 * k) as f32 / 1_000.0;
        assert_eq!((left[k], right[k]), (expected, -expected), "frame {k}");
    }
    assert!(left[480..].iter().all(|s| *s == 0.0));
}

#[test]
fn half_as_fast_plays_each_frame_and_the_halfway_between_by_hand() {
    // Rate 1/2: item frame k plays media frame k/2; an odd k is half way
    // between two frames, a + (b − a) × 0.5 by linear interpolation.
    let media = ramp(48_000);
    let mut player = Player::new();
    player.controller.play(clips(&[varispeed(1, 480.0, 0.5)], &media));
    let (left, _) = player.run(480);
    for k in 0..480usize {
        let a = (k / 2) as f32 / 1_000.0;
        let expected = if k % 2 == 0 { a } else { a + ((k / 2 + 1) as f32 / 1_000.0 - a) * 0.5 };
        assert_eq!(left[k], expected, "frame {k}");
    }
}

/// `frames` of a sine at `hz`, amplitude 0.5, on both channels.
fn sine(frames: usize, hz: f64) -> Arc<Decoded> {
    let wave: Vec<f32> = (0..frames).map(|n| (0.5 * (std::f64::consts::TAU * hz * n as f64 / 48_000.0).sin()) as f32).collect();
    Arc::new(Decoded::new(48_000, 48_000, vec![wave.clone(), wave]))
}

#[test]
fn any_other_rate_is_within_linear_interpolation_s_bound() {
    // A 440 Hz sine at 1.37: the ideal is the sine at 1.37 × 440 Hz.
    // Linear interpolation misses a sine of amplitude A by at most
    // A × w² / 8, w its step in radians a frame (here 0.0576): 2.07e-4
    // for A = 0.5; plus the f32 rounding of each sample.
    let (hz, rate) = (440.0, 1.37);
    let media = sine(48_000, hz);
    let mut player = Player::new();
    player.controller.play(clips(&[varispeed(1, 24_000.0, rate)], &media));
    let (left, _) = player.run(24_000);
    let w = std::f64::consts::TAU * hz / 48_000.0;
    let bound = 0.5 * w * w / 8.0 + 1e-6;
    let worst = (0..24_000)
        .map(|k| (f64::from(left[k]) - 0.5 * (w * k as f64 * rate).sin()).abs())
        .fold(0.0f64, f64::max);
    println!("rate {rate}: worst error {worst:.3e} against the ideal sine, bound {bound:.3e}");
    assert!(worst <= bound, "worst {worst:e} over {bound:e}");
}

#[test]
fn a_reversed_item_plays_its_frames_backwards() {
    // At rate 1: item frame k plays media frame offset + 99 − k, exactly.
    let media = ramp(48_000);
    let mut player = Player::new();
    let mut item = audio(1, 0.0, 100.0 / 48_000.0);
    (item.offset, item.reversed) = (10.0 / 48_000.0, true);
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(100);
    let expected: Vec<f32> = (0..100).map(|k| (109 - k) as f32 / 1_000.0).collect();
    assert_eq!(left, expected);
    // Reversed at rate 2, tape: frame k plays (99 − k) × 2.
    let mut player = Player::new();
    let mut item = varispeed(2, 100.0, 2.0);
    item.reversed = true;
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(100);
    let expected: Vec<f32> = (0..100).map(|k| ((99 - k) * 2) as f32 / 1_000.0).collect();
    assert_eq!(left, expected);
}

#[test]
fn a_looped_item_starts_its_media_again_where_it_runs_out() {
    // 100 frames of media under a 250-frame item, from frame 30: frame k
    // plays (30 + k) mod 100.
    let media = ramp(100);
    let mut player = Player::new();
    let mut item = audio(1, 0.0, 250.0 / 48_000.0);
    (item.offset, item.loop_source) = (30.0 / 48_000.0, true);
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(250);
    let expected: Vec<f32> = (0..250).map(|k| ((30 + k) % 100) as f32 / 1_000.0).collect();
    assert_eq!(left, expected);
    // Twice as fast, looped: 2k mod 100.
    let mut player = Player::new();
    let mut item = varispeed(2, 250.0, 2.0);
    item.loop_source = true;
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(250);
    let expected: Vec<f32> = (0..250).map(|k| ((2 * k) % 100) as f32 / 1_000.0).collect();
    assert_eq!(left, expected);
}

#[test]
fn fades_are_the_item_s_own_frames_after_the_warp() {
    // Rate 2 over 480 frames, fading in over 96 frames and out over 192 of
    // the item (not of its media): frame k is media frame 2k at the fade's
    // level for item frame k.
    let media = ramp(48_000);
    let mut player = Player::new();
    let mut item = varispeed(1, 480.0, 2.0);
    (item.fade_in, item.fade_out) = (Fade::linear(96.0 / 48_000.0), Fade::linear(192.0 / 48_000.0));
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(480);
    for k in 0..480i64 {
        let level = item::fade_level(k, 480, 96, 192) as f32;
        assert_eq!(left[k as usize], (2 * k) as f32 / 1_000.0 * level, "frame {k}");
    }
}
