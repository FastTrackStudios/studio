//! A compressed file read as it plays: the samples decoding it whole gives,
//! from anywhere in it.

use std::path::{Path, PathBuf};

use media::{Frames as _, MediaId, MediaStore as _};
use time::SampleRate;

use crate::{FileStore, Streaming, coded::CodedFrames, stream::AWAY};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn a_compressed_file_reads_from_anywhere_as_decoded_whole() {
    for name in ["tone.flac", "tone.mp3", "tone.m4a", "tone.aiff"] {
        let path = fixtures().join(name);
        let (rate, whole) = crate::read(&path).unwrap();
        let mut file = CodedFrames::open(&path).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!((file.rate(), file.channels()), (rate, whole.len()), "{name}");
        let frames = file.frames() as usize;
        assert!(frames >= whole[0].len(), "{name}: {frames}");
        // On from the start, back, forward past what it leads in with, and
        // over the end.
        for from in [0, 1_000, 2_000, 700, 16_000, 9_000, 9_500, 23_500] {
            let mut into = vec![9.0; 1_000 * whole.len()];
            let count = file.read(from, &mut into);
            assert_eq!(count, 1_000.min(frames - from as usize), "{name} from {from}");
            // AAC's filled-in noise is drawn anew on every pass (its decoder's
            // reset leaves the generator where it was): as near as that, and
            // nothing like the sound a frame earlier or later.
            let aac = name.ends_with("m4a");
            let there = |channel: usize, frame: usize| whole[channel].get(frame).copied().unwrap_or(0.0);
            // How far what was read is from the whole `late` frames on.
            let off = |late: usize| {
                let mut squares = 0.0;
                for (k, sample) in into[..count * whole.len()].iter().enumerate() {
                    squares += (sample - there(k % whole.len(), from as usize + k / whole.len() + late)).powi(2);
                }
                (squares / (count * whole.len()) as f32).sqrt()
            };
            let (placed, late) = (off(0), off(1));
            assert!(
                !aac || placed == 0.0 || placed * 5.0 < late,
                "{name} from {from}: {placed} off, {late} a frame on"
            );
            for (k, sample) in into[..count * whole.len()].iter().enumerate() {
                let (channel, frame) = (k % whole.len(), from as usize + k / whole.len());
                let there = there(channel, frame);
                let near = if aac { 5e-3 } else { 1e-5 };
                assert!(
                    (sample - there).abs() < near,
                    "{name} from {from}, frame {frame}: {sample}, not {there}"
                );
            }
        }
    }
}

/// Its length guessed from its first frames, big ones here, the rest of it
/// would never play: it's loaded whole.
#[test]
fn a_file_whose_length_is_a_guess_isnt_read_as_it_plays() {
    let frame = |header: u8, bytes: usize| {
        let mut frame = vec![0u8; bytes];
        frame[..3].copy_from_slice(&[0xff, 0xfb, header]);
        frame
    };
    let mut file = Vec::new();
    (0..20).for_each(|_| file.extend(frame(0xe4, 960)));
    (0..280).for_each(|_| file.extend(frame(0x14, 96)));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("varying.mp3");
    std::fs::write(&path, file).unwrap();
    assert!(CodedFrames::open(&path).is_err());
}

/// Ten songs of ten stems held whole are more than a computer has.
#[test]
fn a_set_past_the_most_held_reads_the_rest_as_it_plays() {
    let rate = SampleRate::constant(48_000);
    let store = |most_whole| {
        let store = FileStore::new(rate).streaming(Streaming {
            longer_than: 10_000,
            most_whole,
            ..Streaming::at(rate)
        });
        store.set_folder(fixtures().display().to_string());
        store
    };
    let id = |name: &str| MediaId(name.into());
    // The first holds 24,000 frames of two channels, four bytes a sample.
    let small = store(150_000);
    assert!(small.prepare(id("tone.flac")).unwrap(), "held whole");
    assert!(!small.prepare(id("tone.aiff")).unwrap(), "past the most");
    assert!(small.stream(id("tone.aiff"), 0, media::Way::FORWARD).is_some());
    assert!(small.stream(id("tone.flac"), 0, media::Way::FORWARD).is_none(), "as it was");
    // Asked for together, none decoded yet: what they come to counts.
    let together = store(150_000);
    assert!(together.stream(id("tone.flac"), 0, media::Way::FORWARD).is_none());
    assert!(together.stream(id("tone.aiff"), 0, media::Way::FORWARD).is_some());
    // The song before let go makes room.
    let next = store(150_000);
    next.prepare(id("tone.flac")).unwrap();
    assert_eq!(next.forget_unplayed(), 1);
    assert!(next.prepare(id("tone.aiff")).unwrap());
    let ample = store(u64::MAX);
    assert!(ample.prepare(id("tone.flac")).unwrap());
    assert!(ample.prepare(id("tone.aiff")).unwrap());
}

#[test]
fn a_compressed_file_that_comes_back_reads_on() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Keys.flac");
    std::fs::copy(fixtures().join("tone.flac"), &path).unwrap();
    let mut file = CodedFrames::open(&path).unwrap();
    let mut read = |from| {
        let mut into = vec![0.0; 1_000];
        let count = file.read(from, &mut into);
        (count, into)
    };
    let before = read(15_000);
    assert_eq!(before.0, 500);
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, []).unwrap();
    let _ = read(2_000);
    std::fs::write(&path, whole).unwrap();
    std::thread::park_timeout(AWAY * 2);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while read(15_000) != before {
        assert!(std::time::Instant::now() < end, "never read again");
        std::thread::park_timeout(AWAY);
    }
}

#[test]
fn a_peak_job_decodes_one_piece_at_a_time() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("source.flac");
    std::fs::copy(fixtures().join("tone.flac"), &path).unwrap();
    let store = FileStore::new(SampleRate::constant(44_100));
    let mut reader = store.read(MediaId(path.display().to_string())).unwrap();
    assert_eq!(reader.rate(), 48_000);
    let mut piece = vec![0.0; reader.channels() * 256];
    assert_eq!(reader.read(0, &mut piece), 256);
    let (rate, whole) = crate::read(&path).unwrap();
    assert_eq!(reader.rate(), rate);
    for from in (0..reader.frames()).step_by(256) {
        let got = reader.read(from, &mut piece);
        assert_eq!(got, (reader.frames() - from).min(256) as usize);
        for (n, frame) in piece.chunks_exact(reader.channels()).take(got).enumerate() {
            for (ch, &sample) in frame.iter().enumerate() {
                assert_eq!(sample, whole[ch][from as usize + n]);
            }
        }
    }
}
