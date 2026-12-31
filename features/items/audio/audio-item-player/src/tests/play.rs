//! The player, by hand: `process` called block by block with the
//! transport's timeline on its input, frames compared with what the test
//! works out itself. No device, thread or sleep.

use std::sync::Arc;

use crate::{AudioItemPlayer, AudioItemPlayerController, AudioItemPlayerProcessor, Clip, clip};
use audio::Audio;
use audio_item::{AudioItem, ChannelMode};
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
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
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
    let (one, two) = (render(&[whole]), render(&split.all().to_vec()));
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
    #[expect(
        clippy::needless_range_loop,
        reason = "k is the frame: it indexes what was played and goes into what is expected"
    )]
    for k in 0..480usize {
        let a = (k / 2) as f32 / 1_000.0;
        let expected = if k % 2 == 0 {
            a
        } else {
            a + ((k / 2 + 1) as f32 / 1_000.0 - a) * 0.5
        };
        assert_eq!(left[k], expected, "frame {k}");
    }
}

/// `frames` of a sine at `hz`, amplitude 0.5, on both channels.
fn sine(frames: usize, hz: f64) -> Arc<Decoded> {
    let wave: Vec<f32> = (0..frames)
        .map(|n| (0.5 * (std::f64::consts::TAU * hz * n as f64 / 48_000.0).sin()) as f32)
        .collect();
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
        let level = item::fade_level(k, 480, item::FadeFrames::linear(96), item::FadeFrames::linear(192)) as f32;
        assert_eq!(left[k as usize], (2 * k) as f32 / 1_000.0 * level, "frame {k}");
    }
}

/// The energy centroid of `samples[from..to]`, frames: where a burst is,
/// whatever smears it evenly either side.
fn centroid(samples: &[f32], (from, to): (usize, usize)) -> f64 {
    let (mut weighted, mut total) = (0.0f64, 0.0f64);
    for (n, s) in samples[from..to].iter().enumerate() {
        let e = f64::from(*s) * f64::from(*s);
        weighted += e * (from + n) as f64;
        total += e;
    }
    weighted / total
}

/// `frames` of deterministic noise (xorshift), left and right apart.
fn noise(frames: usize) -> Arc<Decoded> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    let left: Vec<f32> = (0..frames).map(|_| next()).collect();
    let right: Vec<f32> = (0..frames).map(|_| next()).collect();
    Arc::new(Decoded::new(48_000, 48_000, vec![left, right]))
}

/// The media as the vocoder reads it straight: frame `at` of the item's
/// content coordinate, `base + direction × at`; silence before `floor`.
struct Direct {
    media: Arc<Decoded>,
    base: i64,
    direction: i64,
    floor: i64,
    /// Silence above it too (a reversed item's first frame).
    ceiling: i64,
}

impl stretch_dsp::pv::Source for Direct {
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]) {
        for (j, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let at = self.base + self.direction * (start + j as i64);
            let frame = |n: usize| {
                (at >= self.floor && at <= self.ceiling)
                    .then_some(at)
                    .and_then(|at| usize::try_from(at).ok())
                    .and_then(|at| self.media.channel(n).get(at).copied())
                    .unwrap_or(0.0)
            };
            (*l, *r) = (frame(0), frame(1));
        }
    }
}

/// The library called directly: from `position` at `ratio` and
/// `transpose`, `frames` frames, in one render.
fn vocoder(source: &mut Direct, position: f64, ratio: f64, transpose: f32, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let mut stretcher = stretch_dsp::pv::Stretcher::new(stretch_dsp::pv::Config::for_sample_rate(48_000.0));
    stretcher.seek(position, ratio, transpose, source);
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    stretcher.render(&mut left, &mut right, ratio, transpose, source);
    (left, right)
}

/// An item of `frames` at frame 0 from content frame 4,800 at `rate`,
/// shifted `semitones`, its pitch kept.
fn kept(frames: f64, rate: f64, semitones: f64) -> Item {
    let mut item = audio(1, 0.0, frames / 48_000.0);
    (item.offset, item.rate, item.pitch, item.preserve_pitch) = (0.1, rate, semitones, true);
    item
}

#[test]
fn a_kept_pitch_rate_and_a_pitch_shift_play_what_the_vocoder_plays_called_directly() {
    let media = noise(96_000);
    for (rate, semitones) in [(1.5, 0.0), (0.75, 0.0), (1.0, 7.0), (1.25, -5.0)] {
        let mut player = Player::new();
        player.controller.play(clips(&[kept(9_600.0, rate, semitones)], &media));
        let (left, right) = player.run(9_600);
        let mut direct = Direct {
            media: media.clone(),
            base: 0,
            direction: 1,
            floor: 0,
            ceiling: i64::MAX,
        };
        let (l, r) = vocoder(&mut direct, 4_800.0, rate, (semitones / 12.0).exp2() as f32, 9_600);
        assert_eq!((left, right), (l, r), "rate {rate}, {semitones} semitones: sample for sample");
    }
}

#[test]
fn a_reversed_kept_pitch_rate_plays_the_vocoder_over_the_media_backwards() {
    // Rate 1.5 over 9,600 item frames from content frame 4,800: the item's
    // last frame (9,599) plays content 4,800 + 9,599 × 1.5; reversed, that
    // is its first, and the vocoder runs back from there.
    let media = noise(96_000);
    let mut item = kept(9_600.0, 1.5, 0.0);
    item.reversed = true;
    let mut player = Player::new();
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(9_600);
    // The voice counts back from the whole frame nearest it (19,199), so its
    // first frame is half a frame in (19,199 − 19,198.5).
    let first = 4_800.0f64 + 9_599.0 * 1.5;
    let base = first.round();
    // Its frames above its first played one (19,198) aren't the item's.
    let mut direct = Direct {
        media: media.clone(),
        base: base as i64,
        direction: -1,
        floor: i64::MIN,
        ceiling: first.floor() as i64,
    };
    let (l, _) = vocoder(&mut direct, base - first, 1.5, 1.0, 9_600);
    assert_eq!(left, l);
}

#[test]
fn the_vocoder_adds_no_latency_a_burst_is_where_it_was() {
    // Silence with a burst of noise 2,400 frames long from content frame
    // 24,000 (its energy centred at 25,200); an item from content 0 at rate
    // 1, pitch shifted: the burst's energy is centred where it was, within
    // 4 ms (192 frames). (Its
    // onset is smeared up to half a frame, 2,048, either way: the window.)
    let mut burst = vec![0.0f32; 48_000];
    for (n, sample) in noise(2_400).channel(0).iter().enumerate() {
        burst[24_000 + n] = *sample;
    }
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![burst.clone(), burst.clone()]));
    let written = centroid(&burst, (0, 48_000));
    for semitones in [12.0, -7.0, 3.0] {
        let mut item = audio(1, 0.0, 1.0);
        (item.pitch, item.preserve_pitch) = (semitones, true);
        let mut player = Player::new();
        player.controller.play(clips(&[item], &media));
        let (left, _) = player.run(48_000);
        let heard = centroid(&left, (0, 48_000));
        println!(
            "pitch {semitones:+}: the burst's energy centred {:+.1} frames from where it was ({written:.1})",
            heard - written
        );
        // Measured: +12 −3.4 frames, −7 +152.2, +3 (see the output): the
        // vocoder's own, the player being it sample for sample (above).
        assert!((heard - written).abs() < 192.0, "{semitones}: {heard} against {written}");
    }
}

#[test]
fn stretch_markers_with_kept_pitch_land_each_marker_where_it_says() {
    // Markers pin content 4,800 at item 0, 14,400 at 4,800 (rate 2) and
    // 19,200 at 14,400 (rate 1/2). The voice runs each chunk at the speed
    // that lands it where the warp says; how far its read position strays
    // from the warp at each marker, measured by a burst in the media there.
    let mut wave = vec![0.0f32; 60_000];
    for (n, sample) in noise(480).channel(0).iter().enumerate() {
        wave[14_400 + n] = *sample;
        wave[19_200 + n] = *sample;
    }
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![wave.clone(), wave]));
    let mut item = audio(1, 0.0, 24_000.0 / 48_000.0);
    item.preserve_pitch = true;
    item.stretch_markers = [(0.0, 4_800.0), (4_800.0, 14_400.0), (14_400.0, 19_200.0)]
        .iter()
        .map(|&(at, source)| item::StretchMarker::new(at / 48_000.0, source / 48_000.0))
        .collect();
    let mut player = Player::new();
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(24_000);
    // The first burst, content 14,400..14,880 at rate 1/2 after its
    // marker: item 4,800..5,760, centred at 5,280; the second, 19,200..
    // 19,680 at rate 1 after its marker: item 14,400..14,880, centred at
    // 14,640.
    let (first, second) = (centroid(&left, (2_000, 9_600)), centroid(&left, (11_000, 18_000)));
    println!(
        "markers: bursts centred {:+.1} and {:+.1} frames from where the warp puts them",
        first - 5_280.0,
        second - 14_640.0
    );
    // Measured −273.1 and +232.2: a new speed takes effect from the
    // vocoder's next hop (1,024 frames), and the voice steers it a chunk
    // (256) at a time. Within 320 frames (6.7 ms).
    assert!(
        (first - 5_280.0).abs() < 320.0 && (second - 14_640.0).abs() < 320.0,
        "{first}, {second}"
    );
}

#[test]
fn stretch_markers_without_kept_pitch_play_the_warp_s_frames() {
    // Markers pin content 0 at item 0 and content 200 at item 100: twice
    // as fast up to frame 100, then unstretched at the item's rate (1).
    let media = ramp(48_000);
    let mut item = varispeed(1, 300.0, 1.0);
    item.stretch_markers = vec![
        item::StretchMarker::new(0.0, 0.0),
        item::StretchMarker::new(100.0 / 48_000.0, 200.0 / 48_000.0),
    ];
    let mut player = Player::new();
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(300);
    #[expect(
        clippy::needless_range_loop,
        reason = "k is the frame: it indexes what was played and goes into what is expected"
    )]
    for k in 0..300usize {
        let frame = if k <= 100 { 2 * k } else { 200 + (k - 100) };
        let expected = frame as f32 / 1_000.0;
        assert!((left[k] - expected).abs() <= 1e-6, "frame {k}: {} against {expected}", left[k]);
    }
}

#[test]
fn a_new_rate_while_playing_is_heard_from_the_next_block() {
    // Rate 2 (tape) for 128 frames (two blocks), then made 1 between
    // blocks: the warp is the item's, so from the next block item frame k
    // plays media frame k.
    let media = ramp(48_000);
    let mut player = Player::new();
    player.controller.play(clips(&[varispeed(1, 960.0, 2.0)], &media));
    let (before, _) = player.run(128);
    assert_eq!(before[127], 254.0 / 1_000.0);
    player.controller.play(clips(&[varispeed(1, 960.0, 1.0)], &media));
    let (after, _) = player.run(128);
    let expected: Vec<f32> = (128..256).map(|k| k as f32 / 1_000.0).collect();
    assert_eq!(after, expected);
}

#[test]
fn a_jump_into_a_vocoder_clip_plays_what_the_vocoder_started_there_plays() {
    // Rate 1.5 with its pitch kept, played from frame 0 for 1,024 frames,
    // then the playhead jumps to item frame 6,400: from there it is the
    // vocoder sought to content 4,800 + 6,400 × 1.5, exactly.
    let media = noise(96_000);
    let mut player = Player::new();
    player.controller.play(clips(&[kept(19_200.0, 1.5, 0.0)], &media));
    player.run(1_024);
    player.at = 6_400;
    let (left, _) = player.run(4_096);
    let mut direct = Direct {
        media: media.clone(),
        base: 0,
        direction: 1,
        floor: 0,
        ceiling: i64::MAX,
    };
    let (l, _) = vocoder(&mut direct, 4_800.0 + 6_400.0 * 1.5, 1.5, 1.0, 4_096);
    assert_eq!(left, l);
}

/// `items`' clips playing `curves` (by item) as their envelopes.
fn clips_with(items: &[Item], media: &Arc<Decoded>, curves: &item::ItemEnvelopes) -> Vec<Clip> {
    items
        .iter()
        .filter_map(|item| crate::clip_with(item, RATE, |_| Some(media.clone()), None, curves.get(&item.id)))
        .collect()
}

fn point(at_frames: f64, value: f64) -> curve::Point {
    curve::Point::new(at_frames / 48_000.0, value)
}

#[test]
fn a_volume_envelope_scales_every_frame_as_worked_out_by_hand() {
    // From 1 at the item's start to 0 at frame 480, linear: frame k at
    // gain 1 − k/480, on both sides; past 480 the last point's 0.
    let media = ramp(48_000);
    let item = audio(1, 0.0, 960.0 / 48_000.0);
    let curves = item::ItemCurves {
        origin: 0.0,
        volume: vec![point(0.0, 1.0), point(480.0, 0.0)],
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[item], &media, &[(ItemId(1), curves)].into_iter().collect()));
    let (left, right) = player.run(960);
    for k in 0..960usize {
        let gain = if k < 480 { 1.0 - k as f64 / 480.0 } else { 0.0 };
        let expected = ((k as f64 / 1_000.0) as f32, gain);
        let level = gain as f32;
        assert_eq!((left[k], right[k]), (expected.0 * level, -expected.0 * level), "frame {k}");
    }
}

/// A fader-scaled item volume envelope (REAPER's take `VOLTYPE 1`) from
/// 0 dB to −12 dB is heard along the fader: −5.6 dB halfway, as REAPER
/// renders it, not the −4.1 dB of a straight line in amplitude.
#[test]
fn a_fader_scaled_volume_envelope_is_heard_along_the_fader() {
    let media = ramp(48_000);
    let item = audio(1, 0.0, 960.0 / 48_000.0);
    let scaling = curve::Scaling::Fader;
    let curves = item::ItemCurves {
        origin: 0.0,
        volume: vec![point(0.0, scaling.to_curve(1.0)), point(480.0, scaling.to_curve(0.25))],
        volume_scaling: scaling,
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[item], &media, &[(ItemId(1), curves)].into_iter().collect()));
    let (left, _) = player.run(960);
    // The media is frame k at k/1000; REAPER's levels halfway and at the end.
    for (k, reaper) in [(240usize, 0.522_02), (600, 0.25)] {
        let gain = f64::from(left[k]) / (k as f64 / 1_000.0);
        assert!((gain - reaper).abs() < 2e-4, "frame {k}: {gain} against {reaper}");
    }
}

#[test]
fn a_mute_envelope_silences_from_its_frame_and_pan_turns_down_the_far_side() {
    // Mute 1 (square) from frame 100 to 200; pan −1 (left) throughout.
    let media = ramp(48_000);
    let item = audio(1, 0.0, 300.0 / 48_000.0);
    let mut on = point(100.0, 1.0);
    on.shape = curve::Shape::Square;
    let mut off = point(200.0, 0.0);
    off.shape = curve::Shape::Square;
    let mut start = point(0.0, 0.0);
    start.shape = curve::Shape::Square;
    let curves = item::ItemCurves {
        origin: 0.0,
        mute: vec![start, on, off],
        pan: vec![point(0.0, -1.0)],
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[item], &media, &[(ItemId(1), curves)].into_iter().collect()));
    let (left, right) = player.run(300);
    for k in 0..300usize {
        let sounds = !(100..200).contains(&k);
        let expected = if sounds { k as f32 / 1_000.0 } else { 0.0 };
        assert_eq!(
            (left[k], right[k]),
            (expected, 0.0),
            "frame {k}: left as is, right turned down by the pan"
        );
    }
}

#[test]
fn a_piece_of_an_item_plays_its_envelopes_from_where_it_is_in_them() {
    // A piece starting 240 frames after its item (a comp's cut): its frame
    // 0 is 240 frames into the item's volume envelope (1 to 0 over 480).
    let media = ramp(48_000);
    let mut piece = audio(1, 240.0 / 48_000.0, 240.0 / 48_000.0);
    piece.offset = 240.0 / 48_000.0;
    let curves = item::ItemCurves {
        origin: 0.0,
        volume: vec![point(0.0, 1.0), point(480.0, 0.0)],
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[piece], &media, &[(ItemId(1), curves)].into_iter().collect()));
    let (left, _) = player.run(480);
    #[expect(
        clippy::needless_range_loop,
        reason = "k is the frame: it indexes what was played and goes into what is expected"
    )]
    for k in 240..480usize {
        let gain = (1.0 - k as f64 / 480.0) as f32;
        assert_eq!(left[k], k as f32 / 1_000.0 * gain, "frame {k}");
    }
}

#[test]
fn the_playing_take_s_volume_envelope_is_its_own() {
    // Two takes' curves over the timeline: 0..240 frames take A at 0.5,
    // 240..480 take B at 0.25. A piece of each plays its own.
    let media = ramp(48_000);
    let first = audio(1, 0.0, 240.0 / 48_000.0);
    let mut second = audio(1, 240.0 / 48_000.0, 240.0 / 48_000.0);
    second.offset = 240.0 / 48_000.0;
    let take = |from: f64, to: f64, value: f64| item::TakeCurve {
        from: from / 48_000.0,
        to: to / 48_000.0,
        volume: vec![point(0.0, value)],
        ..Default::default()
    };
    let curves = item::ItemCurves {
        origin: 0.0,
        takes: vec![take(0.0, 240.0, 0.5), take(240.0, 480.0, 0.25)],
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[first, second], &media, &[(ItemId(1), curves)].into_iter().collect()));
    let (left, _) = player.run(480);
    assert_eq!(left[100], 0.1 * 0.5);
    assert_eq!(left[300], 0.3 * 0.25);
}

#[test]
fn a_pitch_envelope_plays_through_the_vocoder_its_value_taken_each_chunk() {
    // Up 0 to +12 semitones over 9,600 frames at rate 1, pitch kept: the
    // vocoder called directly, in the player's chunks (its 64-frame
    // blocks), each at the curve's value where it starts.
    let media = noise(96_000);
    let mut item = kept(9_600.0, 1.0, 0.0);
    item.preserve_pitch = true;
    let curves = item::ItemCurves {
        origin: 0.0,
        pitch: vec![point(0.0, 0.0), point(9_600.0, 12.0)],
        ..Default::default()
    };
    let mut player = Player::new();
    player
        .controller
        .play(clips_with(&[item], &media, &[(ItemId(1), curves.clone())].into_iter().collect()));
    let (left, _) = player.run(9_600);
    let mut source = Direct {
        media: media.clone(),
        base: 0,
        direction: 1,
        floor: 0,
        ceiling: i64::MAX,
    };
    let transpose = |k: usize| ((curve::value_at(&curves.pitch, k as f64 / 48_000.0).unwrap() / 12.0).exp2()) as f32;
    let mut stretcher = stretch_dsp::pv::Stretcher::new(stretch_dsp::pv::Config::for_sample_rate(48_000.0));
    stretcher.seek(4_800.0, 1.0, transpose(0), &mut source);
    let (mut l, mut r) = (vec![0.0f32; 9_600], vec![0.0f32; 9_600]);
    for k in (0..9_600).step_by(64) {
        stretcher.render(&mut l[k..k + 64], &mut r[k..k + 64], 1.0, transpose(k), &mut source);
    }
    assert_eq!(left, l);
}

/// An item at 257.49368 s reading its media from 226.96351 s (a slip edit
/// from the Coco drums): both fall between frames at 48 kHz (.64 and .48
/// of one). REAPER reads media frame `t + round((offset − position)·48 000)`
/// at timeline frame `t`; rounding the position and the offset apart was a
/// frame late.
#[test]
fn an_items_media_lines_up_with_the_timeline_as_reaper_rounds_it() {
    let (position, offset) = (257.493_68, 226.963_51);
    let mut item = audio(1, position, 0.5);
    item.offset = offset;
    let start = (position * 48_000.0).round() as i64;
    let against = ((offset - position) * 48_000.0).round() as i64;
    assert_eq!(crate::first_frame(&item, RATE), start + against);
    assert_ne!(
        start + against,
        (offset * 48_000.0).round() as i64,
        "rounded apart, it's a frame off"
    );
}

#[test]
fn a_stretched_item_cut_from_a_ring_starts_in_it_with_no_click() {
    // A low drum's ring, an item cut from the middle of it and drawn out:
    // its first frame is the ring's there, and no step in it is sharper
    // than the ring's own by more than a little.
    let ring: Vec<f32> = (0..96_000)
        .map(|n| (0.4 * (-f64::from(n) / 30_000.0).exp() * (std::f64::consts::TAU * 61.0 * f64::from(n) / 48_000.0).sin()) as f32)
        .collect();
    let sharpest = |x: &[f32]| x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![ring.clone(), ring.clone()]));
    let mut player = Player::new();
    player.controller.play(clips(&[kept(4_800.0, 0.75, 0.0)], &media));
    let (left, _) = player.run(4_700);
    assert!((left[0] - ring[4_800]).abs() < 0.08, "{} against {}", left[0], ring[4_800]);
    assert!(
        sharpest(&left) < 2.0 * sharpest(&ring),
        "{} against {}",
        sharpest(&left),
        sharpest(&ring)
    );
}

#[test]
fn mics_of_one_kit_stretched_keep_their_phases_by_one_guide() {
    // Two mics, and one that hears both: stretched by one guide, what each
    // plays adds up to what the third plays, at every frame.
    let made = |f: &dyn Fn(f64) -> f64| {
        let channel: Vec<f32> = (0..96_000).map(|n| f(f64::from(n) / 48_000.0) as f32).collect();
        Arc::new(Decoded::new(48_000, 48_000, vec![channel.clone(), channel]))
    };
    let ring = |hz: f64, late: f64| {
        move |t: f64| {
            if t < late {
                0.0
            } else {
                0.4 * (-6.0 * (t - late)).exp() * (std::f64::consts::TAU * hz * (t - late)).sin()
            }
        }
    };
    let (kick, tom) = (ring(61.0, 0.1), ring(143.0, 0.1004));
    let media = [
        ("kick", made(&kick)),
        ("tom", made(&tom)),
        ("both", made(&|t| kick(t) + tom(t))),
        ("over", made(&|t| 0.5 * kick(t - 0.003) + 0.7 * tom(t - 0.002))),
    ];
    let play = |name: &str, guided: bool| {
        let mut item = kept(9_600.0, 0.5, 0.0);
        item.data = AudioItem {
            guide: guided.then(|| audio_item::Guide {
                source: "over".into(),
                later: 0.0025,
            }),
            ..AudioItem::new(name)
        }
        .to_data();
        let found = |audio: &AudioItem| {
            media
                .iter()
                .find(|(name, _)| *name == audio.source.0)
                .map(|(_, media)| media.clone())
        };
        let mut player = Player::new();
        player.controller.play(clip(&item, RATE, found));
        player.run(9_600).0
    };
    let apart = |guided: bool| {
        let (kick, tom, both) = (play("kick", guided), play("tom", guided), play("both", guided));
        both.iter()
            .zip(kick.iter().zip(&tom))
            .map(|(both, (kick, tom))| (both - kick - tom).abs())
            .fold(0.0, f32::max)
    };
    assert!(play("both", true).iter().any(|sample| sample.abs() > 0.1), "it plays");
    assert!(apart(true) < 1e-4, "guided: {}", apart(true));
    assert!(apart(false) > 1e-3, "each by itself they drift: {}", apart(false));
}

#[test]
fn a_looped_item_that_never_loops_keeps_its_guide() {
    // REAPER loops every item it imports: a slice stretched inside its file
    // is phased by its guide all the same; one that does start its file
    // again isn't.
    let media = noise(96_000);
    let mut item = kept(9_600.0, 1.0, 0.0);
    item.loop_source = true;
    item.data = AudioItem {
        guide: Some(audio_item::Guide {
            source: "over".into(),
            later: 0.0,
        }),
        ..AudioItem::new("kick")
    }
    .to_data();
    let made = |item: &Item| clip(item, RATE, |_| Some(media.clone())).expect("it plays");
    item.stretch_markers = vec![
        item::StretchMarker::new(0.0, 0.1),
        item::StretchMarker::new(0.1, 0.22),
        item::StretchMarker::new(0.2, 0.3),
    ];
    let inside = made(&item);
    assert!(inside.guide.is_some() && !inside.looped);
    // The whole of the file, stretched back to its own length.
    item.length = 2.0;
    item.stretch_markers = vec![
        item::StretchMarker::new(0.0, 0.0),
        item::StretchMarker::new(1.0, 1.1),
        item::StretchMarker::new(2.0, 2.0),
    ];
    assert!(made(&item).guide.is_some());
    item.length = 3.0;
    let over = made(&item);
    assert!(over.guide.is_none() && over.looped);
}

#[test]
fn glued_stereo_nulls_against_playback_with_gain_pitch_and_overlapping_fades() {
    let media = noise(96_000);
    let mut first = kept(9_600.0, 1.0, 5.0);
    first.fade_out = Fade::linear(0.025);
    let mut source = AudioItem::new("ramp.wav");
    source.gain = 0.45;
    let mut second = source.item(ItemId(2), TrackId(1), 0.175, 0.225);
    second.fade_in = Fade::linear(0.025);
    let items = [first, second];
    let mut original = Player::new();
    original.controller.play(clips(&items, &media));
    let expected = original.run(19_200);
    assert!(expected.0.iter().any(|x| x.abs() > 0.01));
    let (mut left, mut right) = (Vec::new(), Vec::new());
    crate::glue::play(clips(&items, &media), RATE, 0, 19_200, &mut |l, r| {
        left.extend_from_slice(l);
        right.extend_from_slice(r);
        Ok(())
    })
    .unwrap();
    let print = Arc::new(Decoded::new(48_000, 48_000, vec![left, right]));
    let mut glued = Player::new();
    glued.controller.play(clips(&[audio(3, 0.0, 0.4)], &print));
    assert_eq!(expected, glued.run(19_200));
}

/// The same cymbal edit can cross a marker in a device block, a guard
/// block, or the last short block before a loop. All must play the same.
#[test]
fn a_stretched_voice_is_independent_of_callback_boundaries() {
    use crate::{
        voice::{Frames, Voice},
        warp::Warp,
    };
    struct Tone;
    impl Frames for Tone {
        fn frame(&mut self, at: i64) -> (f32, f32) {
            let value = (at as f32 * 0.13).sin();
            (value, -value)
        }
    }

    let mut item = audio(1, 0.0, 3343.0 / 48_000.0);
    item.stretch_markers = [(0., 4800.), (2013., 6813.), (3343., 7877.)]
        .into_iter()
        .map(|(at, source)| item::StretchMarker::new(at / 48_000., source / 48_000.))
        .collect();
    let play = |block: i64| {
        let voice = Voice::new(Warp::of(&item, 48_000.), 0., false, Default::default(), 48_000.);
        let mut out = Vec::new();
        for start in [0, 117] {
            let mut from = start;
            while from < 3343 {
                let until = (from + block).min(3343);
                voice.play((from, until), &mut Tone, |_, l, r| out.push((l, r)));
                from = until;
            }
        }
        out
    };
    let whole = play(1024);
    assert!(whole.iter().any(|(l, _)| l.abs() > 0.1));
    for block in [32, 64, 128, 137, 256] {
        let split = play(block);
        assert_eq!(split.len(), whole.len());
        assert_eq!(split.iter().zip(&whole).position(|(x, y)| x != y), None, "block {block}");
    }
}

#[test]
fn constant_levels_cover_only_the_flat_part_between_placed_fades() {
    let mut item = audio(1, 0., 0.02);
    (item.fade_in, item.fade_out) = (Fade::linear(0.002), Fade::linear(0.004));
    let mut clip = clips(&[item], &ramp(960)).pop().unwrap();
    clip.fade_edges.fade_in_from = 0.25;
    for from in 0..960 {
        for until in [from + 1, (from + 64).min(960)] {
            if let Some(levels) = clip.fixed_levels(from, until) {
                for k in from..until {
                    assert_eq!(clip.levels(k), levels);
                }
            }
        }
    }
    assert_eq!(clip.fixed_levels(96, 120), None);
    assert_eq!(clip.fixed_levels(97, 769), Some(clip.levels(97)));
    assert_eq!(clip.fixed_levels(97, 770), None);
}

#[test]
fn an_inverted_item_nulls_against_itself() {
    let mut opposite = audio(2, 0., 1.);
    opposite.data.insert("inverted".into(), item::KindValue::Flag(true));
    let mut player = Player::new();
    player.controller.play(clips(&[audio(1, 0., 1.), opposite], &ramp(48000)));
    let (left, right) = player.run(512);
    assert!(left.iter().chain(&right).all(|s| *s == 0.));
}

/// Struck chords: each a sharp attack and a ring of its own, at `at`.
fn strokes(at: &[f64], frames: usize) -> Arc<Decoded> {
    let mut out = vec![0.0f32; frames];
    for (n, start) in at.iter().enumerate() {
        let first = (start * 48_000.0).round() as usize;
        for (k, slot) in out[first..].iter_mut().enumerate() {
            let t = k as f64 / 48_000.0;
            let note = [220.0, 330.0, 277.2, 165.0][n % 4];
            let ring: f64 = [1.0, 2.0, 3.01]
                .iter()
                .map(|times| (std::f64::consts::TAU * note * times * t).sin() / times)
                .sum();
            let click = (std::f64::consts::TAU * 3_000.0 * t).sin() * (-t / 0.002).exp();
            *slot += (0.25 * ring * (-t / 0.35).exp() + 0.5 * click) as f32;
        }
    }
    Arc::new(Decoded::new(48_000, 48_000, vec![out]))
}

/// What's left of `there` once `here` is taken from it, dB of `there`.
fn left_over(there: &[f32], here: &[f32]) -> f64 {
    let power = |of: &mut dyn Iterator<Item = f64>| of.map(|x| x * x).sum::<f64>();
    let rest = power(&mut there.iter().zip(here).map(|(a, b)| f64::from(a - b)));
    10.0 * (rest / power(&mut there.iter().map(|a| f64::from(*a)))).log10()
}

/// The same, of how loud each frequency is through time, whatever its
/// phase: a vocoder keeps the one and not the other.
fn left_over_spectrum(there: &[f32], here: &[f32]) -> f64 {
    const WINDOW: usize = 1_024;
    let magnitudes = |of: &[f32]| -> Vec<f64> {
        of.chunks_exact(WINDOW)
            .flat_map(|chunk| {
                // Every other bin to 6 kHz.
                (1..128).step_by(2).map(move |bin| {
                    let turn = std::f64::consts::TAU * bin as f64 / WINDOW as f64;
                    let (re, im) = chunk.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, x)| {
                        let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / WINDOW as f64).cos();
                        let (sin, cos) = (turn * n as f64).sin_cos();
                        (re + f64::from(*x) * window * cos, im + f64::from(*x) * window * sin)
                    });
                    f64::hypot(re, im)
                })
            })
            .collect()
    };
    let (there, here) = (magnitudes(there), magnitudes(here));
    let rest: f64 = there.iter().zip(&here).map(|(a, b)| (a - b).powi(2)).sum();
    10.0 * (rest / there.iter().map(|a| a * a).sum::<f64>()).log10()
}

#[test]
fn a_warp_and_its_inverse_null_to_each_modes_floor_and_attacks_keep_their_edge() {
    use audio_item::StretchMode;
    let played = [0.1, 0.62, 1.08, 1.61];
    let grid = [0.1, 0.6, 1.1, 1.6];
    let frames = 96_000;
    let media = strokes(&played, frames);
    // Pitch kept (none: like tape), each stroke moved from one place to the other and back.
    let moved = |media: &Arc<Decoded>, mode: Option<StretchMode>, from: &[f64], to: &[f64]| {
        let mut item = audio(1, 0.0, frames as f64 / 48_000.0);
        item.preserve_pitch = mode.is_some();
        audio_item::set_stretch_mode(&mut item.data, mode.unwrap_or_default());
        item.stretch_markers = from.iter().zip(to).map(|(from, to)| item::StretchMarker::new(*to, *from)).collect();
        let mut player = Player::new();
        player.controller.play(clips(&[item], media));
        player.run(frames).0
    };
    let original = media.channel(0).to_vec();
    let mut edges = Vec::new();
    let mut failed = false;
    // Each mode, and the most that may be left: its floor as measured, and 1 dB.
    for (mode, floor) in [
        (None, -48.8),
        (Some(StretchMode::Balanced), -19.8),
        (Some(StretchMode::Attacks), -31.6),
        (Some(StretchMode::Sustained), -16.3),
    ] {
        let there = moved(&media, mode, &played, &grid);
        let there_media = Arc::new(Decoded::new(48_000, 48_000, vec![there.clone()]));
        let back = moved(&there_media, mode, &grid, &played);
        let rest = left_over(&original, &back);
        // Each attack's first 8 ms, where the marker puts it.
        let edge = played
            .iter()
            .zip(grid)
            .map(|(from, to)| {
                let [from, to] = [*from, to].map(|at| (at * 48_000.0).round() as usize);
                left_over(&original[from..from + 384], &there[to..to + 384])
            })
            .fold(f64::MIN, f64::max);
        let rest = if mode.is_none() {
            rest
        } else {
            left_over_spectrum(&original, &back)
        };
        eprintln!("{mode:?}: {rest:.1} dB left, attacks {edge:.1} dB");
        failed |= rest >= floor;
        edges.push(edge);
        // Nothing pinned anywhere else is the item itself, to the sample.
        assert_eq!(moved(&media, mode, &[], &[]), original);
    }
    assert!(!failed, "a mode leaves more than its floor");
    // An attack kept is the attack itself; the other modes move its phase.
    assert!(edges[2] < -60.0 && edges[1] > -6.0 && edges[3] > -6.0, "{edges:?}");
}

/// A drum's 100 ms tail drawn out over 400 ms: the vocoder fills it with
/// sound of the same level, and no grain is heard over and over.
#[test]
fn a_tail_drawn_out_to_a_quarter_does_not_buzz() {
    let media = noise(48_000);
    let mut item = audio(1, 0.0, 0.43);
    item.preserve_pitch = true;
    // 30 ms as played, then 100 ms of the file over 400 ms.
    item.stretch_markers = [(0.0, 0.2), (0.03, 0.23), (0.43, 0.33)]
        .iter()
        .map(|&(at, source)| item::StretchMarker::new(at, source))
        .collect();
    let mut player = Player::new();
    player.controller.play(clips(&[item], &media));
    let (left, _) = player.run(20_640);
    let tail: Vec<f64> = left[4_800..19_200].iter().map(|&v| f64::from(v)).collect();
    let energy: f64 = tail.iter().map(|v| v * v).sum();
    let level = (energy / tail.len() as f64).sqrt();
    // Even noise between -0.5 and 0.5.
    let source = 0.5 / 3f64.sqrt();
    assert!(
        (level / source - 1.0).abs() < 0.3,
        "the tail's level kept: {level:.3} against {source:.3}"
    );
    // Its likeness to itself at any lag a grain could repeat at.
    let worst = (200..2_000)
        .step_by(8)
        .map(|lag| tail.iter().zip(&tail[lag..]).map(|(a, b)| a * b).sum::<f64>() / energy)
        .fold(0.0_f64, f64::max);
    assert!(worst < 0.25, "no grain repeated: {worst:.3}");
}
