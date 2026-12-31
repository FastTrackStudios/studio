//! A small WAV project's render, pinned to its bytes before the media
//! reading path changed (compressed formats, streaming, peaks): what a
//! WAV-only project renders must never move. Two files written here (one at
//! the engine's rate, one at 44.1 kHz, resampled), three items, rendered
//! offline; the samples' bits hashed (FNV-1a, 64-bit).

use super::studio_parts;
use std::path::Path;

use crate::{Config, Output};
use audio_item::AudioItem;
use item::{Item, ItemAction, ItemId};
use project::Project;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

fn write(path: &Path, rate: u32, channels: u16, frames: usize, bits: u16) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: bits,
        sample_format: if bits == 32 {
            hound::SampleFormat::Float
        } else {
            hound::SampleFormat::Int
        },
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        for channel in 0..channels {
            let value = ((n as f64 * (0.031 + f64::from(channel) * 0.007)).sin() * 0.6) as f32;
            if bits == 32 {
                writer.write_sample(value).unwrap();
            } else {
                writer.write_sample((value * 32_767.0) as i16).unwrap();
            }
        }
    }
    writer.finalize().unwrap();
}

fn fnv(samples: &[f32]) -> u64 {
    samples.iter().fold(0xcbf2_9ce4_8422_2325, |hash, sample| {
        sample
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
    })
}

/// The render of the project: the 48 kHz file alone (`resampled` false),
/// or with the 44.1 kHz one too.
fn render(resampled: bool) -> Vec<f32> {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("a.wav"), 48_000, 2, 30_000, 16);
    write(&folder.path().join("b.wav"), 44_100, 1, 20_000, 32);
    let config = Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    };
    // Playing from the first block, the metronome off: the media as read,
    // with no fade-in on play (that's the transport's, not the media's).
    let engine = studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    let item = |id: u64, track: u64, source: &str, position: f64, length: f64, offset: f64| {
        let mut item = Item::new(ItemId(id), TrackId(track), audio_item::KIND, position, length);
        item.data = AudioItem::new(source).to_data();
        item.offset = offset;
        ItemAction::AddItem { item }.into()
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "A"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "B"),
            }
            .into(),
            item(1, 1, "a.wav", 0.0, 0.5, 0.0),
            item(2, 1, "a.wav", 0.4, 0.2, 0.1),
        ])
        .unwrap();
    if resampled {
        engine.project.execute(item(3, 2, "b.wav", 0.1, 0.4, 0.0)).unwrap();
    }
    let mut samples = Vec::new();
    engine.render_into(36_000, &mut samples).unwrap();
    assert!(samples.iter().any(|sample| *sample != 0.0));
    samples
}

/// Integer to float, gains and sums: the same on every machine.
#[test]
fn a_small_wav_projects_render_is_pinned_to_its_bytes() {
    assert_eq!(fnv(&render(false)), PINNED, "a WAV project's render moved");
}

/// With a file resampled (rubato's FFT, whose rounding may differ between
/// processors): pinned where it was recorded. On another architecture,
/// record its value the same way (a run before any media change).
#[test]
#[cfg(target_arch = "aarch64")]
fn a_wav_project_with_a_resampled_file_renders_as_it_did() {
    assert_eq!(fnv(&render(true)), PINNED_RESAMPLED, "a resampled WAV's render moved");
}

/// Offline, a long file streams through a window that waits for its
/// frames (#1478): the engine holds a second or so of it, not all of it
/// (decoding every file whole took a long session to 24 GB), and a render
/// is the same however fast it runs, nothing missed.
#[test]
fn an_offline_engine_streams_a_long_file_through_a_window_that_waits() {
    use media::MediaStore as _;
    let folder = tempfile::tempdir().unwrap();
    let frames = 48_000 * 40;
    write(&folder.path().join("long.wav"), 48_000, 1, frames, 16);
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    let window = engine.media.stream("long.wav".into(), 0, media::Way::FORWARD).expect("streamed");
    assert!(window.waits(), "offline, a read waits for its frames");
    let whole_bytes = frames * std::mem::size_of::<f32>();
    assert!(
        window.bytes() * 20 < whole_bytes,
        "{} bytes held of a {whole_bytes}-byte file",
        window.bytes()
    );
    for at in [30 * 48_000_u64, 0, 12 * 48_000] {
        assert!(window.read_waiting(at, at + 512).is_some(), "frame {at}, waited for");
    }
    assert_eq!(engine.media_underruns(), 0);
}

/// Playing from a device, two clips of one long file share one window, and
/// a locate while playing finds where it lands already read (#990): no
/// clip-block comes up short.
#[test]
fn clips_of_one_file_share_a_window_and_a_locate_lands_on_audio_already_read() {
    play_streamed_clips(None);
}

#[test]
fn play_immediately_after_a_stopped_seek_has_the_first_streamed_block() {
    play_streamed_clips(Some(8.0));
}

fn play_streamed_clips(start: Option<f64>) {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), 48_000, 1, 48_000 * 30, 16);
    let engine = studio_parts::start(Config {
        output: Output::Null,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let item = |id: u64, position: f64, length: f64| {
        let mut item = Item::new(ItemId(id), TrackId(1), audio_item::KIND, position, length);
        item.data = AudioItem::new("long.wav").to_data();
        item.offset = position;
        ItemAction::AddItem { item }.into()
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "A"),
            }
            .into(),
            item(1, 0.0, 10.0),
            item(2, 10.0, 20.0),
        ])
        .unwrap();
    let heard = engine.device_heard().expect("the null device");
    let wait = |seconds: f64| {
        let until = heard.frames() + (seconds * 48_000.0) as u64;
        while heard.frames() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    if let Some(seconds) = start {
        engine
            .execute(crate::EngineAction::Transport(TransportAction::Seek { seconds }))
            .unwrap();
    }
    engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
    wait(0.3);
    assert_eq!(engine.media_underruns(), 0, "no missing blocks at start {start:?}");
    assert_eq!(engine.media_streamed().0, 1, "one window for the file both clips play");
    engine
        .execute(crate::EngineAction::Transport(TransportAction::Seek { seconds: 21.0 }))
        .unwrap();
    wait(0.3);
    assert_eq!(engine.media_underruns(), 0, "nothing short, before or after the locate");
    assert!(heard.loudest() > 0.1, "the clips sound");
}

/// Recorded at `e084e92a9` (airlock, aarch64), before the media reading path changed.
const PINNED: u64 = 9_680_456_686_347_638_162;
/// Recorded on aarch64 after renders took the longer filter (#2776,
/// `Quality::Best`) and its half frame of lead was gone; with the filter
/// before (`Quality::Good`) this render is still
/// 17_462_349_481_623_526_880, the value pinned until then. `media-store`
/// holds every filter to a tone's own time
/// (`every_filter_is_in_time_at_every_common_rate`).
#[allow(dead_code, reason = "pinned for the targets the resampled test runs on")]
const PINNED_RESAMPLED: u64 = 6_381_848_305_679_834_269;
