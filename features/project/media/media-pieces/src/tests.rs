//! Read in any order, a piece is what the whole file has there.

use std::io::Cursor;

use super::*;

const RATE: u32 = 44_100;

/// A sweep a little over two seconds long, no two places of it alike: a
/// 16-bit WAV of two channels.
fn wav() -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = Cursor::new(Vec::new());
    let mut wav = hound::WavWriter::new(&mut bytes, spec).unwrap();
    for n in 0..100_000_u32 {
        let t = f64::from(n) / f64::from(RATE);
        let sample = (t * (200.0 + 300.0 * t) * std::f64::consts::TAU).sin() * 12_000.0;
        wav.write_sample(sample as i16).unwrap();
        wav.write_sample((sample * 0.5) as i16).unwrap();
    }
    wav.finalize().unwrap();
    bytes.into_inner()
}

fn whole(pieces: &mut Pieces) -> Vec<f32> {
    let mut all = vec![0.0; pieces.frames() as usize * usize::from(pieces.channels())];
    pieces.read(0, &mut all).unwrap();
    all
}

/// Every piece of `bytes`, last to first and then hopping about, against the
/// file read once from its start.
fn is_the_same_in_any_order(bytes: Vec<u8>, extension: &str) {
    const PIECE: usize = 16_384;
    let open = || Pieces::open(Cursor::new(bytes.clone()), Some(extension)).unwrap();
    let all = whole(&mut open());
    assert!(all.iter().any(|sample| sample.abs() > 0.1), "{extension}: it sounds");
    let mut pieces = open();
    let channels = usize::from(pieces.channels());
    let count = all.len().div_ceil(PIECE * channels);
    let order = (0..count).rev().chain((0..count).map(|n| n * 7 % count));
    for n in order {
        let mut piece = vec![9.0; PIECE * channels];
        pieces.read((n * PIECE) as u64, &mut piece).unwrap();
        let expected = &all[n * PIECE * channels..all.len().min((n + 1) * PIECE * channels)];
        let furthest = expected.iter().zip(&piece).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(furthest < 1e-6, "{extension}, piece {n}: {furthest}");
        assert!(piece[expected.len()..].iter().all(|sample| *sample == 0.0), "silent past its end");
    }
}

#[test]
fn a_wav_read_in_any_order() {
    is_the_same_in_any_order(wav(), "wav");
}

/// `ffmpeg` makes the rest, where there is one.
fn made(codec: &[&str], extension: &str) -> Option<Vec<u8>> {
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (folder.path().join("in.wav"), folder.path().join(format!("out.{extension}")));
    std::fs::write(&from, wav()).unwrap();
    let ran = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&from)
        .args(codec)
        .arg(&to)
        .status();
    if !ran.is_ok_and(|status| status.success()) {
        eprintln!("skipped: no ffmpeg that makes {extension}");
        return None;
    }
    std::fs::read(to).ok()
}

#[test]
fn compressed_files_read_in_any_order() {
    for (codec, extension) in [
        (&["-c:a", "libmp3lame", "-b:a", "192k"][..], "mp3"),
        (&["-c:a", "libmp3lame", "-q:a", "2", "-write_xing", "0"], "mp3"),
        // Without the noise its decoder makes up as it goes, never the same twice.
        (&["-c:a", "aac", "-b:a", "192k", "-aac_pns", "0"], "m4a"),
        (&["-c:a", "flac"], "flac"),
        (&["-c:a", "libvorbis"], "ogg"),
    ] {
        if let Some(bytes) = made(codec, extension) {
            is_the_same_in_any_order(bytes, extension);
        }
    }
}

#[test]
fn a_piece_that_runs_over_the_one_before_reads_nothing_again() {
    let mut pieces = Pieces::open(Cursor::new(wav()), Some("wav")).unwrap();
    let all = whole(&mut Pieces::open(Cursor::new(wav()), Some("wav")).unwrap());
    let mut piece = vec![0.0; 4_000];
    for n in 0..40_u64 {
        // Three hundred frames of the last one again, as a resampled piece asks.
        let from = n * 1_700;
        pieces.read(from, &mut piece).unwrap();
        assert_eq!(piece[..], all[from as usize * 2..][..4_000]);
    }
    assert_eq!(pieces.jumps, 0);
}

#[test]
fn what_is_no_sound_file_is_refused() {
    assert!(Pieces::open(Cursor::new(b"not a sound file at all".to_vec()), Some("mp3")).is_err());
}
