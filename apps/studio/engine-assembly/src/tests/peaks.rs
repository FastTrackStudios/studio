//! An audio item's media gets its peaks without anyone asking: built off
//! the audio thread once the item is in the project, held by the engine's
//! peak store and cached beside the media, as old Studio cached them.

use super::studio_parts;
use std::time::{Duration, Instant};

use crate::{Config, Output};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use media::PeakStore as _;
use project::Project;
use track::{Track, TrackAction, TrackId};

#[test]
fn an_audio_items_media_has_its_peaks_built_and_cached() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("Media")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(folder.path().join("Media/Tone.wav"), spec).unwrap();
    for n in 0..48_000 {
        writer.write_sample(((n as f32 * 0.05).sin() * 16_000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Tone"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("Media/Tone.wav").item(ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
        ])
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let peaks = loop {
        if let Some(peaks) = engine.peaks.peaks("Media/Tone.wav".into()) {
            break peaks;
        }
        assert!(Instant::now() < deadline, "no peaks after 10 s");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((peaks.rate, peaks.levels.len()), (48_000, 3));
    let loudest = peaks.levels[0].pairs.iter().map(|(max, _)| *max).fold(0.0, f32::max);
    assert!((loudest - 16_000.0 / 32_768.0).abs() < 0.01, "{loudest}");
    assert!(
        folder.path().join("Media/Peaks/Tone.wav.sessionpeaks").is_file(),
        "cached beside the media"
    );
}
