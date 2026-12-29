//! A plain item is heard in one go, exactly as one sample at a time.

use audio_item::{AudioItem, ChannelMode};
use item::{Item, ItemId};
use track::TrackId;

use super::support::{Memory, Noise, RATE};
use crate::audio;

/// What `item` plays of `channels` at `t`, worked out for that moment alone.
fn at(item: &Item, channels: &[Vec<f32>], t: f64) -> f64 {
    let since = (t - item.position).min(item.end() - t);
    let content = item.content_time(t) * f64::from(RATE);
    if since < 0.0 || content < 0.0 {
        return 0.0;
    }
    let sample = |channel: &Vec<f32>, k: usize| channel.get(k).map_or(0.0, |sample| f64::from(*sample));
    let (k, frac) = (content as usize, content.fract());
    let between = |channel| sample(channel, k) * (1.0 - frac) + sample(channel, k + 1) * frac;
    let mean = channels.iter().map(between).sum::<f64>() / channels.len() as f64;
    let fade = |into: f64, over: f64| if over > 0.0 { (into / over).min(1.0) } else { 1.0 };
    mean * 0.5 * fade(t - item.position, item.fade_in.seconds) * fade(item.end() - t, item.fade_out.seconds)
}

#[test]
fn a_plain_item_sounds_as_it_does_one_sample_at_a_time() {
    let mut noise = Noise::new(3);
    // Slow enough that a rounding of where it's read makes no difference.
    let mut wave = |hz: f64| -> Vec<f32> {
        let begins = f64::from(noise.next());
        (0..2 * RATE)
            .map(|n| ((begins + hz * f64::from(n) / f64::from(RATE)) * std::f64::consts::TAU).sin() as f32)
            .collect()
    };
    let (left, right) = (wave(110.0), wave(70.0));
    let media = Memory::with_channels([("bass.wav", vec![left.clone(), right.clone()])]);
    let sides = [
        (ChannelMode::Normal, vec![left.clone(), right.clone()]),
        (ChannelMode::Left, vec![left]),
        (ChannelMode::Right, vec![right]),
    ];
    // Where it is, what of the recording it starts with, how fast, its fades:
    // it begins before the recording does, and plays on after its end.
    let plays = [
        (0.5, 0.0, 1.0, (0.0, 0.0)),
        (0.25, 0.3, 1.0, (0.01, 0.2)),
        (0.123_456_7, 0.333_333, 1.0, (0.5, 0.6)),
        (0.0, 1.5, 1.0, (0.0, 0.1)),
        (0.4, -0.2, 1.0, (0.1, 0.0)),
        (0.1, 0.2, 1.3, (0.05, 0.05)),
        (0.7, 0.1, 0.6, (0.7, 0.7)),
    ];
    for (channels, played) in sides {
        for (position, offset, rate, (fade_in, fade_out)) in plays {
            let audio = AudioItem {
                channels,
                gain: 0.5,
                ..AudioItem::new("bass.wav")
            };
            let mut item = audio.item(ItemId(1), TrackId(1), position, 1.0);
            (item.offset, item.rate) = (offset, rate);
            (item.fade_in.seconds, item.fade_out.seconds) = (fade_in, fade_out);
            // From before it, from inside it, and to inside it.
            for span in [(0.0, 2.0), (0.8, 1.2), (0.6, 0.9)] {
                let heard = audio::hear(&media, std::slice::from_ref(&item), span).expect("heard");
                for (i, sample) in heard.samples.iter().enumerate() {
                    let t = heard.time(i);
                    let ought = at(&item, &played, t);
                    // On its very edge, or its recording's, it may begin a sample sooner or later.
                    let edges = [t - item.position, t - item.end(), item.content_time(t)];
                    let edge = edges.iter().any(|from| from.abs() < 1.5 / heard.rate);
                    assert!(
                        edge || (f64::from(*sample) - ought).abs() < 1e-4,
                        "{channels:?} {position} {offset} {rate} at {t}: {sample} for {ought}"
                    );
                }
            }
        }
    }
}
