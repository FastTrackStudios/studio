//! The fixture session the web engine is tested on: five tracks of
//! made-up audio (noise hits, a bass line, a chord, a vocal, a bus), with
//! volumes, pans, a mute, fades, an item offset and a send into the bus.
//! Each file is longer than a few chunks, so streaming is exercised.

use std::path::Path;

use audio_item::AudioItem;
use item::{Fade, ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::ProjectAction;
use routing::{Channels, Destination, RoutingAction, Send, SendId};
use track::{Track, TrackAction, TrackId};

pub const RATE: u32 = 48_000;
/// How long the session is rendered, frames: 4 seconds.
pub const FRAMES: u64 = 4 * RATE as u64;

/// A repeatable noise.
fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
}

fn write(path: &Path, channels: u16, seconds: f32, sample: impl Fn(u32, u16) -> f32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..(seconds * RATE as f32) as u32 {
        for channel in 0..channels {
            writer.write_sample(sample(n, channel)).unwrap();
        }
    }
    writer.finalize().unwrap();
}

/// The session's media, written into `folder`, and the actions that make
/// its project. The media ids are the file names.
pub fn make(folder: &Path) -> Vec<ProjectAction> {
    let tau = std::f32::consts::TAU;
    let rate = RATE as f32;
    let hits: Vec<f32> = {
        let mut seed = 7;
        (0..RATE * 5).map(|_| noise(&mut seed)).collect()
    };
    write(&folder.join("drums.wav"), 2, 5.0, |n, channel| {
        let t = (n % (RATE / 2)) as f32 / rate; // a hit every half second
        hits[n as usize] * (-t * 30.0).exp() * if channel == 0 { 0.5 } else { 0.4 }
    });
    write(&folder.join("bass.wav"), 1, 5.0, |n, _| (n as f32 * 55.0 * tau / rate).sin() * 0.5);
    write(&folder.join("keys.wav"), 2, 5.0, |n, channel| {
        let t = n as f32 / rate;
        let notes = if channel == 0 { [261.6, 329.6] } else { [392.0, 523.3] };
        notes.iter().map(|hz| (t * hz * tau).sin() * 0.15).sum()
    });
    write(&folder.join("vox.wav"), 1, 5.0, |n, _| {
        let t = n as f32 / rate;
        (t * 440.0 * tau + (t * 5.0 * tau).sin() * 2.0).sin() * 0.3
    });

    let (drums, bass, keys, vox, bus) = (TrackId(1), TrackId(2), TrackId(3), TrackId(4), TrackId(5));
    let track = |id, name: &str| {
        ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(id, name),
        })
    };
    let item = |id, track, file: &str, position, length| AudioItem::new(file).item(ItemId(id), track, position, length);
    let mut keys_item = item(3, keys, "keys.wav", 1.0, 2.5);
    keys_item.offset = 0.25;
    keys_item.fade_in = Fade::linear(0.1);
    keys_item.fade_out = Fade::linear(0.2);
    let mut send = Send::new(
        SendId(1),
        keys,
        Destination::Track {
            track: bus,
            channels: Channels::STEREO,
        },
    );
    send.gain = 0.5;
    vec![
        track(drums, "Drums"),
        track(bass, "Bass"),
        track(keys, "Keys"),
        track(vox, "Vox"),
        track(bus, "Bus"),
        ItemAction::AddItem {
            item: item(1, drums, "drums.wav", 0.0, 4.0),
        }
        .into(),
        ItemAction::AddItem {
            item: item(2, bass, "bass.wav", 0.5, 3.0),
        }
        .into(),
        ItemAction::AddItem { item: keys_item }.into(),
        ItemAction::AddItem {
            item: item(4, vox, "vox.wav", 0.0, 4.0),
        }
        .into(),
        MixerAction::SetVolume {
            id: StripId::Track(bass),
            gain: 0.5,
        }
        .into(),
        MixerAction::SetPan {
            id: StripId::Track(bass),
            pan: -0.4,
        }
        .into(),
        MixerAction::SetPan {
            id: StripId::Track(keys),
            pan: 0.3,
        }
        .into(),
        MixerAction::SetMute {
            id: StripId::Track(vox),
            muted: true,
        }
        .into(),
        MixerAction::SetVolume {
            id: StripId::Track(bus),
            gain: 0.8,
        }
        .into(),
        RoutingAction::AddSend { send }.into(),
    ]
}
