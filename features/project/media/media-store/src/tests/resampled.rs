//! A file at another rate read as it plays: the frames `load` holds after
//! resampling it whole, sample for sample, however it's read.

use media::Frames;

use crate::{resample, resampled::Resampled, stream::WavFrames};

/// A 44.1 kHz stereo WAV of `frames` frames, as `streaming.rs` writes them.
fn wav(folder: &std::path::Path, frames: u32) -> std::path::PathBuf {
    wav_at(folder, 44_100, frames)
}

/// A stereo WAV at `rate` of `frames` frames.
fn wav_at(folder: &std::path::Path, rate: u32, frames: u32) -> std::path::PathBuf {
    let path = folder.join(format!("at-{rate}.wav"));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for n in 0..frames {
        let x = (n.wrapping_mul(7_919) % 65_535) as i32 - 32_767;
        writer.write_sample(x).unwrap();
        writer.write_sample(-x).unwrap();
    }
    writer.finalize().unwrap();
    path
}

/// What `load` holds: the whole file read and resampled to 48 kHz.
fn whole(path: &std::path::Path) -> Vec<Vec<f32>> {
    let (rate, channels) = crate::read(path).unwrap();
    resample(channels, rate, 48_000, crate::Quality::Good).unwrap()
}

/// `count` frames read from `from`, a channel each.
fn read(stream: &mut Resampled<WavFrames>, from: u64, count: usize) -> Vec<Vec<f32>> {
    let mut into = vec![0.0; count * 2];
    let got = stream.read(from, &mut into);
    (0..2)
        .map(|c| into[..got * 2].iter().skip(c).step_by(2).copied().collect())
        .collect()
}

fn same(stream: &mut Resampled<WavFrames>, whole: &[Vec<f32>], from: u64, count: usize) {
    let got = read(stream, from, count);
    let wanted = count.min(whole[0].len() - from as usize);
    for (c, channel) in got.iter().enumerate() {
        assert_eq!(channel.len(), wanted, "read {count} from {from}");
        for (k, sample) in channel.iter().enumerate() {
            let at = from as usize + k;
            assert_eq!(
                sample.to_bits(),
                whole[c][at].to_bits(),
                "channel {c}, frame {at} (read {count} from {from})"
            );
        }
    }
}

#[test]
fn reading_on_in_pieces_gives_what_resampling_it_whole_does() {
    let folder = tempfile::tempdir().unwrap();
    let path = wav(folder.path(), 3 * 44_100 + 517);
    let whole = whole(&path);
    let mut stream = Resampled::new(WavFrames::open(&path).unwrap(), 48_000).unwrap();
    assert_eq!(stream.frames(), whole[0].len() as u64, "as many frames as load keeps");
    assert_eq!(stream.rate(), 48_000);
    let mut at = 0;
    for piece in [4_800, 1, 1_023, 4_800, 17, 9_999].iter().cycle() {
        if at >= stream.frames() {
            break;
        }
        same(&mut stream, &whole, at, *piece);
        at += *piece as u64;
    }
}

#[test]
fn a_jump_anywhere_gives_what_resampling_it_whole_does() {
    let folder = tempfile::tempdir().unwrap();
    let path = wav(folder.path(), 3 * 44_100 + 517);
    let whole = whole(&path);
    let mut stream = Resampled::new(WavFrames::open(&path).unwrap(), 48_000).unwrap();
    let end = stream.frames();
    // Forward, back, to the very start, into the last chunk and its tail,
    // and a read that runs off the end.
    for (from, count) in [
        (100_000, 4_800),
        (2_000, 4_800),
        (0, 3_000),
        (77_777, 1),
        (end - 2_000, 4_800),
        (end - 1, 1),
        (50_000, 2_048),
        (51_000, 2_048),
    ] {
        same(&mut stream, &whole, from, count);
    }
}

#[test]
fn a_jump_past_a_period_starts_in_step_with_going_through_from_the_start() {
    // 10 s: three periods of 147 chunks (163,840 frames out each at 48 kHz),
    // so a jump starts the resampler again on a later one.
    let folder = tempfile::tempdir().unwrap();
    let path = wav(folder.path(), 10 * 44_100 + 517);
    let whole = whole(&path);
    let mut stream = Resampled::new(WavFrames::open(&path).unwrap(), 48_000).unwrap();
    let period = 163_840;
    // Either side of a period's start, inside its first block (which starts
    // a period earlier), well into it, back to the first, and the end.
    for (from, count) in [
        (period - 1, 3),
        (period + 1, 4_800),
        (period + 100, 700),
        (2 * period + 5_000, 4_800),
        (period - 2_000, 9_000),
        (3_000, 1_000),
        (stream.frames() - 300, 1_000),
    ] {
        same(&mut stream, &whole, from, count);
    }
}

#[test]
fn every_common_rate_reads_what_resampling_it_whole_does() {
    let folder = tempfile::tempdir().unwrap();
    for rate in [22_050, 32_000, 88_200, 96_000] {
        let path = wav_at(folder.path(), rate, 7 * rate + 333);
        let whole = whole(&path);
        let mut stream = Resampled::new(WavFrames::open(&path).unwrap(), 48_000).unwrap_or_else(|why| panic!("{rate} Hz: {why}"));
        let end = stream.frames();
        let mut at = 0;
        while at < 48_000 {
            same(&mut stream, &whole, at, 4_800);
            at += 4_800;
        }
        for (from, count) in [
            (end / 2, 4_800),
            (end / 3, 1_000),
            (end - 500, 1_000),
            (100, 200),
            (end * 4 / 5, 9_000),
        ] {
            same(&mut stream, &whole, from, count);
        }
    }
}

#[test]
fn a_jump_primes_only_the_preceding_fft_block() {
    struct Counted(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl Frames for Counted {
        fn rate(&self) -> u32 {
            44_100
        }
        fn frames(&self) -> u64 {
            44_100 * 3600
        }
        fn channels(&self) -> usize {
            1
        }
        fn read(&mut self, _: u64, into: &mut [f32]) -> usize {
            self.0.fetch_add(into.len(), std::sync::atomic::Ordering::Relaxed);
            into.fill(0.25);
            into.len()
        }
    }
    let read = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut stream = Resampled::new(Counted(read.clone()), 48_000).unwrap();
    let mut block = [0.0; 256];
    assert_eq!(stream.read(48_000 * 1_801, &mut block), 256);
    assert!(
        read.load(std::sync::atomic::Ordering::Relaxed) <= 3 * 588,
        "read {} source frames to land",
        read.load(std::sync::atomic::Ordering::Relaxed)
    );
}

#[test]
fn good_keeps_the_previous_whole_file_filter() {
    use rubato::{FftFixedIn, Resampler};
    let input: Vec<_> = (0..8192).map(|n| (n as f32 * 0.37).sin()).collect();
    let mut old = FftFixedIn::<f32>::new(44_100, 48_000, 1_024, 2, 1).unwrap();
    let mut expected = Vec::new();
    for part in input.chunks_exact(1_024) {
        expected.extend_from_slice(&old.process(&[part], None).unwrap()[0]);
    }
    let actual = resample(vec![input], 44_100, 48_000, crate::Quality::Good).unwrap();
    let kept = &expected[old.output_delay()..];
    assert_eq!(kept, &actual[0][..kept.len()]);
}
