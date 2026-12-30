//! Session ships LAME separately. Load only the signed or installed copy,
//! never a library from the current song, the user's PATH or a remote request.
use super::drive::Result;
use libloading::Library;
use std::{
    ffi::c_void,
    fs::File,
    io::{Seek, Write},
    path::Path,
    time::Duration,
};

type Handle = *mut c_void;
type Set = unsafe extern "C" fn(Handle, i32) -> i32;
type Finish = unsafe extern "C" fn(Handle) -> i32;
type Samples = unsafe extern "C" fn(Handle, *const f32, *const f32, i32, *mut u8, i32) -> i32;
type Tag = unsafe extern "C" fn(Handle, *mut u8, usize) -> usize;
type Flush = unsafe extern "C" fn(Handle, *mut u8, i32) -> i32;

struct Encoder<'a>(Handle, libloading::Symbol<'a, Finish>);
impl Drop for Encoder<'_> {
    fn drop(&mut self) {
        // SAFETY: one successful lame_init, still owning the library and handle.
        unsafe {
            (self.1)(self.0);
        }
    }
}

pub(super) fn encode(wav: &Path, mp3: &Path, ready: Option<&dyn Fn() -> Result<bool>>) -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or("Missing installation directory")?;
    let path = if cfg!(target_os = "macos") {
        dir.join("../Frameworks/libmp3lame.dylib")
    } else {
        dir.join("libmp3lame.so.0")
    };
    let mut reader = hound::WavReader::open(wav)?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels);
    if !(1..=2).contains(&channels) || !(8000..=384000).contains(&spec.sample_rate) {
        return Err("Unsupported mix format".into());
    }
    // SAFETY: signatures follow lame.h. Symbols borrow the installed library.
    // Resolve the destructor before allocating, and keep the handle on this worker.
    let library = unsafe { Library::new(path)? };
    let (encoder, encode, flush, tag) = unsafe {
        let close = library.get::<Finish>(b"lame_close")?;
        let handle = library.get::<unsafe extern "C" fn() -> Handle>(b"lame_init")?();
        if handle.is_null() {
            return Err("Cannot start the MP3 encoder".into());
        }
        let encoder = Encoder(handle, close);
        for (name, value) in [
            ("lame_set_in_samplerate", spec.sample_rate as i32),
            ("lame_set_num_channels", channels as i32),
            ("lame_set_brate", 256),
            ("lame_set_bWriteVbrTag", 1),
        ] {
            if library.get::<Set>(name.as_bytes())?(handle, value) < 0 {
                return Err("Unsupported MP3 settings".into());
            }
        }
        if library.get::<Finish>(b"lame_init_params")?(handle) < 0 {
            return Err("Cannot prepare the MP3 encoder".into());
        }
        (
            encoder,
            library.get::<Samples>(b"lame_encode_buffer_ieee_float")?,
            library.get::<Flush>(b"lame_encode_flush")?,
            library.get::<Tag>(b"lame_get_lametag_frame")?,
        )
    };
    let scale = 2.0f32.powi(1 - i32::from(spec.bits_per_sample));
    let mut samples: Box<dyn Iterator<Item = hound::Result<f32>> + '_> = match spec.sample_format {
        hound::SampleFormat::Float => Box::new(reader.samples::<f32>()),
        hound::SampleFormat::Int => Box::new(reader.samples::<i32>().map(move |x| x.map(|n| n as f32 * scale))),
    };
    let mut output = File::create_new(mp3)?;
    let mut pcm = [[0f32; 4096]; 2];
    let mut bytes = [0u8; 16384];
    loop {
        if let Some(check) = ready {
            while !check()? {
                std::thread::park_timeout(Duration::from_millis(200));
            }
        }
        let mut count = 0;
        while count < pcm[0].len() {
            let Some(x) = samples.next() else { break };
            pcm[0][count] = checked(x?)?;
            if channels == 2 {
                pcm[1][count] = checked(samples.next().ok_or("Incomplete frame")??)?;
            }
            count += 1;
        }
        // SAFETY: both planes contain count initialized floats. The buffer
        // exceeds LAME's 1.25 * frames + 7200 bound and lives through the call.
        let size = unsafe {
            if count == 0 {
                flush(encoder.0, bytes.as_mut_ptr(), bytes.len() as i32)
            } else {
                encode(
                    encoder.0,
                    pcm[0].as_ptr(),
                    pcm[1].as_ptr(),
                    count as i32,
                    bytes.as_mut_ptr(),
                    bytes.len() as i32,
                )
            }
        };
        output.write_all(bytes.get(..size as usize).ok_or("MP3 encoding failed")?)?;
        if count == 0 {
            // No ID3 precedes LAME's reserved frame. Replace it with the
            // final delay and padding so comments align with the WAV.
            // SAFETY: the encoder has flushed and bytes is writable for its full length.
            let len = unsafe { tag(encoder.0, bytes.as_mut_ptr(), bytes.len()) };
            if len == 0 || len > bytes.len() || output.stream_position()? < len as u64 {
                return Err("Missing MP3 timing".into());
            }
            output.rewind()?;
            output.write_all(&bytes[..len])?;
            return Ok(());
        }
    }
}

// A plug-in can output invalid or extreme floating point samples. LAME
// can abort the host on those inputs, so check at both file boundaries.
pub(super) fn checked(sample: f32) -> Result<f32> {
    if !sample.is_finite() || sample.abs() > 1000.0 {
        return Err("Invalid audio sample".into());
    }
    Ok(sample)
}

/// Decode independently of the encoder. Run from the installation layout
/// with an absolute path to a test decoder, even when PATH is empty.
#[test]
#[ignore = "needs the staged shared library and a reference decoder"]
fn click_stays_on_its_sample() {
    let decoder = std::env::var_os("SESSION_TEST_DECODER").unwrap();
    let dir = tempfile::tempdir().unwrap();
    for rate in [44100u32, 48000, 96000] {
        let wav = dir.path().join("click.wav");
        let mp3 = dir.path().join(format!("{rate}.mp3"));
        let mut writer = hound::WavWriter::create(
            &wav,
            hound::WavSpec {
                channels: 2,
                sample_rate: rate,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for frame in 0..rate {
            for _ in 0..2 {
                writer.write_sample(if frame == rate / 2 { 0.8f32 } else { 0.0 }).unwrap();
            }
        }
        writer.finalize().unwrap();
        encode(&wav, &mp3, None).unwrap();
        let decoded = std::process::Command::new(&decoder)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(mp3)
            .args(["-ar", &rate.to_string(), "-ac", "1", "-f", "f32le", "-"])
            .output()
            .unwrap();
        assert!(decoded.status.success());
        assert_eq!(decoded.stdout.len(), rate as usize * 4);
        let peak = decoded
            .stdout
            .chunks_exact(4)
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()).abs())
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert!(peak.1 > 0.1);
        assert_eq!(peak.0, rate as usize / 2);
    }
}
