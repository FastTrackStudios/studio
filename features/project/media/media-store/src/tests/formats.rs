//! Every format the store reads, decoded to the same tone: half a second,
//! 440 Hz at 0.5 on the left, 660 Hz at 0.25 on the right (how the
//! fixtures were made: `tests/fixtures/README.md`). The WAV variants are
//! written here. Lossless formats come back within their quantization;
//! lossy ones keep the tone's level, pitch and length within what the codec
//! may change.

use std::path::{Path, PathBuf};

use crate::FileStore;
use media::{MediaId, MediaStore};
use time::SampleRate;

const RATE: u32 = 48_000;
const FRAMES: usize = 24_000;
/// The tone: per channel, its level and its frequency.
const TONE: [(f64, f64); 2] = [(0.5, 440.0), (0.25, 660.0)];

fn expected(channel: usize, frame: usize, rate: u32) -> f32 {
    let (level, hz) = TONE[channel];
    (level * (2.0 * std::f64::consts::PI * hz * frame as f64 / f64::from(rate)).sin()) as f32
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The file `name` in `folder`, loaded by a store at [`RATE`].
fn load(folder: &Path, name: &str) -> std::sync::Arc<media::Decoded> {
    let store = FileStore::new(SampleRate::constant(RATE));
    store.set_folder(folder.display().to_string());
    let id = MediaId(name.into());
    let info = store.load(id.clone()).unwrap_or_else(|why| panic!("{name}: {why:?}"));
    assert_eq!((info.rate, info.channels), (RATE, 2), "{name}");
    store.audio(id).expect("loaded")
}

/// Sample for sample, within `tolerance`.
fn same_tone(name: &str, decoded: &media::Decoded, tolerance: f32) {
    assert_eq!(decoded.frames(), FRAMES, "{name}: its length");
    for channel in 0..2 {
        let samples = decoded.channel(channel);
        let worst = (0..FRAMES)
            .map(|k| (samples[k] - expected(channel, k, RATE)).abs())
            .fold(0.0, f32::max);
        assert!(worst <= tolerance, "{name}, channel {channel}: {worst} off");
    }
}

/// The tone's level (RMS) within `level_off` (a fraction), its pitch (zero
/// crossings) within 1 %, and its length within `slack` frames (encoder
/// padding).
fn like_the_tone(name: &str, decoded: &media::Decoded, slack: usize, level_off: f64) {
    let frames = decoded.frames();
    assert!(frames.abs_diff(FRAMES) <= slack, "{name}: {frames} frames, not about {FRAMES}");
    for (channel, (level, hz)) in TONE.iter().enumerate() {
        // The middle, away from the codec's ramps at either end.
        let middle = &decoded.channel(channel)[4_000..20_000];
        let rms = (middle.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / middle.len() as f64).sqrt();
        let wanted = level / 2f64.sqrt();
        assert!(
            (rms - wanted).abs() / wanted < level_off,
            "{name}, channel {channel}: level {rms}, not {wanted}"
        );
        let crossings = middle.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
        let heard = crossings as f64 / 2.0 / (middle.len() as f64 / f64::from(RATE));
        assert!((heard - hz).abs() / hz < 0.01, "{name}, channel {channel}: {heard} Hz, not {hz}");
    }
}

#[test]
fn flac_decodes_to_the_tone_within_16_bit_quantization() {
    same_tone("tone.flac", &load(&fixtures(), "tone.flac"), 2.0 / 32_768.0);
}

#[test]
fn aiff_decodes_to_the_tone_within_16_bit_quantization() {
    same_tone("tone.aiff", &load(&fixtures(), "tone.aiff"), 2.0 / 32_768.0);
}

#[test]
fn a_flac_at_44_1_khz_is_resampled_to_the_engines_rate() {
    let decoded = load(&fixtures(), "tone-44100.flac");
    assert_eq!(decoded.info.source_rate, 44_100);
    // The resampler's own error, away from the ends.
    assert_eq!(decoded.frames(), FRAMES);
    for channel in 0..2 {
        let samples = decoded.channel(channel);
        let worst = (2_000..FRAMES - 2_000)
            .map(|k| (samples[k] - expected(channel, k, RATE)).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-3, "channel {channel}: {worst} off");
    }
}

#[test]
fn ogg_vorbis_decodes_to_the_tone() {
    // The last granule says where it ends: exactly the tone's length.
    like_the_tone("tone.ogg", &load(&fixtures(), "tone.ogg"), 0, 0.03);
}

#[test]
fn mp3_decodes_to_the_tone() {
    // MP3 frames are 1,152 samples: the encoder pads the last, and its
    // delay, unless the file says (LAME's header), is heard as silence first.
    // LAME wrote it 0.45 dB quiet (ffmpeg's own decoder hears the same
    // RMS, 0.3361, in the middle): within 6 %.
    like_the_tone("tone.mp3", &load(&fixtures(), "tone.mp3"), 2_400, 0.06);
}

#[test]
fn aac_in_m4a_decodes_to_the_tone() {
    // AAC frames are 1,024 samples, with the encoder's priming before them.
    // symphonia reads no MP4 edit list, so they stay in.
    like_the_tone("tone.m4a", &load(&fixtures(), "tone.m4a"), 2_100, 0.03);
}

/// A file's count of its frames was taken as exact: a fragmented M4A, whose
/// header says 0, was silent.
#[test]
fn what_a_file_says_it_holds_trims_its_last_packet_and_never_more() {
    let aac = |decoded: usize, declared: Option<u64>| crate::kept(decoded, declared, false, 1_024);
    assert_eq!(aac(480_256, Some(0)), 480_256, "a fragmented M4A");
    assert_eq!(aac(480_256, Some(10_000)), 480_256, "an M4A counted in milliseconds");
    assert_eq!(aac(480_256, Some(311_296)), 480_256, "a guess from the first frames' size");
    assert_eq!(aac(480_256, Some(479_232)), 480_256, "a guess a packet short");
    assert_eq!(aac(480_256, None), 480_256);
    assert_eq!(aac(480_256, Some(480_000)), 480_000, "the last packet's padding");
    assert_eq!(aac(480_256, Some(500_000)), 480_256, "less there than it says");
    assert_eq!(crate::kept(24_576, Some(24_000), true, 256), 24_000, "an Ogg stream's last granule");
}

/// Its length was guessed from its first frames, big ones here, and the
/// rest was cut off.
#[test]
fn an_mp3_of_varying_frames_with_no_header_is_read_to_its_end() {
    // Silence at 48 kHz in stereo, 1,152 samples a frame: 20 frames at
    // 320 kbit/s, then 280 at 32.
    let frame = |header: u8, bytes: usize| {
        let mut frame = vec![0u8; bytes];
        frame[..3].copy_from_slice(&[0xff, 0xfb, header]);
        frame
    };
    let mut file = Vec::new();
    (0..20).for_each(|_| file.extend(frame(0xe4, 960)));
    (0..280).for_each(|_| file.extend(frame(0x14, 96)));
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("varying.mp3"), file).unwrap();
    assert_eq!(load(folder.path(), "varying.mp3").frames(), 300 * 1_152);
}

/// The tone as a WAV file of `spec`, with `extra` chunks after `fmt `.
fn write_wav(path: &Path, spec: hound::WavSpec) {
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for k in 0..FRAMES {
        for channel in 0..2 {
            let sample = expected(channel, k, RATE);
            match (spec.sample_format, spec.bits_per_sample) {
                (hound::SampleFormat::Float, _) => writer.write_sample(sample).unwrap(),
                (hound::SampleFormat::Int, bits) => {
                    let full = f64::from(1u32 << (bits - 1));
                    writer.write_sample((f64::from(sample) * full).round() as i32).unwrap();
                }
            }
        }
    }
    writer.finalize().unwrap();
}

fn spec(bits: u16, format: hound::SampleFormat) -> hound::WavSpec {
    hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: bits,
        sample_format: format,
    }
}

#[test]
fn wav_at_24_bit_and_as_float_decodes_within_their_quantization() {
    let folder = tempfile::tempdir().unwrap();
    write_wav(&folder.path().join("24.wav"), spec(24, hound::SampleFormat::Int));
    write_wav(&folder.path().join("float.wav"), spec(32, hound::SampleFormat::Float));
    write_wav(&folder.path().join("16.wav"), spec(16, hound::SampleFormat::Int));
    same_tone("24.wav", &load(folder.path(), "24.wav"), 1.0 / 8_388_608.0);
    same_tone("float.wav", &load(folder.path(), "float.wav"), 0.0);
    same_tone("16.wav", &load(folder.path(), "16.wav"), 1.0 / 32_768.0);
}

/// Old Studio's check: a 24-bit stereo BWF with a `bext` chunk, a float WAV
/// and a 16-bit FLAC of the same signal decode to the same f32, within
/// 1/2^23 (the FLAC within its own 16 bits).
#[test]
fn a_broadcast_wav_with_a_bext_chunk_reads_as_its_plain_twin() {
    let folder = tempfile::tempdir().unwrap();
    let plain = folder.path().join("plain.wav");
    write_wav(&plain, spec(24, hound::SampleFormat::Int));
    std::fs::write(folder.path().join("bwf.wav"), with_bext(&std::fs::read(&plain).unwrap())).unwrap();
    let (plain, bwf) = (load(folder.path(), "plain.wav"), load(folder.path(), "bwf.wav"));
    for channel in 0..2 {
        assert_eq!(plain.channel(channel), bwf.channel(channel), "channel {channel}");
    }
    write_wav(&folder.path().join("float.wav"), spec(32, hound::SampleFormat::Float));
    let float = load(folder.path(), "float.wav");
    let flac = load(&fixtures(), "tone.flac");
    for channel in 0..2 {
        for k in 0..FRAMES {
            let (b, f) = (bwf.channel(channel)[k], float.channel(channel)[k]);
            assert!((b - f).abs() <= 1.0 / 8_388_608.0, "channel {channel}, frame {k}: {b} against {f}");
            assert!(
                (flac.channel(channel)[k] - f).abs() <= 2.0 / 32_768.0,
                "the FLAC, channel {channel}, frame {k}"
            );
        }
    }
}

/// `wav` with a 602-byte `bext` chunk (the Broadcast Wave description,
/// originator, date and time, zeroed) put before its `data` chunk.
fn with_bext(wav: &[u8]) -> Vec<u8> {
    let data = wav.windows(4).position(|four| four == b"data").expect("a data chunk");
    let mut bext = b"bext".to_vec();
    bext.extend(602u32.to_le_bytes());
    let mut body = vec![0u8; 602];
    body[..13].copy_from_slice(b"Studio's test");
    bext.extend(body);
    let mut out = wav[..data].to_vec();
    out.extend(&bext);
    out.extend(&wav[data..]);
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    out
}

#[test]
fn a_file_that_is_no_audio_is_unreadable_not_a_panic() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("notes.mp3"), b"these are not samples").unwrap();
    std::fs::write(folder.path().join("broken.wav"), b"RIFF\x10\x00\x00\x00WAVEfmt nonsense").unwrap();
    let store = FileStore::new(SampleRate::constant(RATE));
    store.set_folder(folder.path().display().to_string());
    for name in ["notes.mp3", "broken.wav"] {
        let refused = store.load(MediaId(name.into()));
        assert!(matches!(refused, Err(media::MediaError::Unreadable { .. })), "{name}: {refused:?}");
    }
}
