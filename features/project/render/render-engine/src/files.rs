//! A render request made into files: [`render::plan`]'s files, each
//! rendered through a fresh mix of its own ([`Mixdown::start`]), its tail
//! to its end or until silence, converted to the format's rate (rubato's
//! FFT resampler, as media is), to mono if asked, measured, brought to the
//! normalising target, and written in its sample type. A file is written
//! beside its final name and renamed only once whole: a render stopped or
//! failed part way leaves no partial file.
//!
//! Integer samples are rounded, not dithered: old Studio wrote 32-bit
//! float only and never dithered (`daw/audio/sample/src/write.rs` at
//! `6985ad98f`: "nothing to dither"); its one dither was an Airwindows
//! float dither (`dsp-core/src/audio/dither.rs`), for float output.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use render::{Channels, FileType, Format, Hears, ListenError, Mixdown, PlannedFile, RenderRequest, RenderedFile, Sample, TAIL_QUIET_MS};

use crate::{Work, measure};

/// Frames rendered at a time between looks at whether to stop.
const BLOCK: u64 = 8_192;

/// Interleaved stereo at `from`'s rate as `to`'s, `frames` long there.
pub(crate) fn resample(samples: &[f32], from: u32, to: u32, frames: usize) -> Result<Vec<f32>, ListenError> {
    use rubato::{FftFixedIn, Resampler};
    if from == to {
        let mut same = samples.to_vec();
        same.resize(frames * 2, 0.0);
        return Ok(same);
    }
    let failed = |why: String| ListenError::Failed { why };
    let chunk = 1024;
    let mut resampler = FftFixedIn::<f64>::new(from as usize, to as usize, chunk, 2, 2).map_err(|why| failed(why.to_string()))?;
    let delay = resampler.output_delay();
    let mut input = [vec![0.; chunk], vec![0.; chunk]];
    let mut out = Vec::with_capacity(frames * 2);
    let mut skip = delay;
    let mut source = samples.chunks_exact(2);
    // Feed silence through the tail and discard the converter's delay.
    while out.len() < frames * 2 {
        for i in 0..chunk {
            let pair = source.next().unwrap_or(&[0., 0.]);
            input[0][i] = f64::from(pair[0]);
            input[1][i] = f64::from(pair[1]);
        }
        let made = resampler.process(&input, None).map_err(|why| failed(why.to_string()))?;
        let from = skip.min(made[0].len());
        skip -= from;
        let until = made[0].len().min(from + frames - out.len() / 2);
        for i in from..until {
            out.extend([made[0][i] as f32, made[1][i] as f32]);
        }
    }
    Ok(out)
}

/// Render `frames` of `mix` into `into`, a block at a time, `work` told.
fn pull(mixing: &mut dyn render::Mixing, frames: u64, into: &mut Vec<f32>, work: &mut Work<'_>) -> Result<(), ListenError> {
    let mut left = frames;
    while left > 0 {
        let now = left.min(BLOCK);
        let from = into.len();
        mixing.render(now, into).map_err(|why| ListenError::Failed { why })?;
        work.heard(&into[from..]);
        work.advance(now)?;
        left -= now;
    }
    Ok(())
}

/// One planned file rendered at the mix's rate, interleaved stereo: its
/// range, then its tail (to its end, or until `until_db` holds for
/// [`TAIL_QUIET_MS`]).
pub fn rendered(
    mix: &dyn Mixdown,
    hears: &Hears,
    file: &PlannedFile,
    tail_s: f64,
    until_db: Option<f64>,
    work: &mut Work<'_>,
) -> Result<Vec<f32>, ListenError> {
    let rate = mix.rate();
    let total = file.frames(rate);
    let tail = ((tail_s * f64::from(rate)) + 0.5) as u64;
    let range = total.saturating_sub(tail.min(total));
    let upto = file.from + total as f64 / f64::from(rate);
    let mut mixing = mix.start(hears, file.from, upto).map_err(|why| ListenError::Failed { why })?;
    let mut samples = Vec::with_capacity(total as usize * 2);
    pull(&mut *mixing, range, &mut samples, work)?;
    match until_db {
        None => pull(&mut *mixing, total - range, &mut samples, work)?,
        Some(db) => {
            let quiet = 10_f32.powf(db as f32 / 20.0);
            let step = (u64::from(rate) * u64::from(TAIL_QUIET_MS) / 1000).max(1);
            let mut left = total - range;
            while left > 0 {
                let now = left.min(step);
                let start = samples.len();
                pull(&mut *mixing, now, &mut samples, work)?;
                left -= now;
                if samples[start..].iter().all(|s| s.abs() < quiet) {
                    break;
                }
            }
        }
    }
    work.losses = mixing.losses().to_vec();
    Ok(samples)
}

/// Stereo as the format's channels.
fn channels(samples: Vec<f32>, format: Format) -> Vec<f32> {
    match format.channels {
        Channels::Stereo => samples,
        Channels::Mono => samples.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) / 2.0).collect(),
    }
}

/// Where a planned path is on disk: beside the song.
#[must_use]
pub fn on_disk(folder: &str, path: &str) -> PathBuf {
    Path::new(folder).join(path)
}

/// Write `samples` (interleaved, the format's channels) as `path`, whole
/// or not at all.
///
/// # Errors
///
/// The folder or file couldn't be made, or a file type not written yet.
pub fn write(path: &Path, samples: &[f32], format: Format) -> Result<(), ListenError> {
    write_wav(path, samples, format, true)
}

/// Publish a bounce only if nobody else took this name while it rendered.
pub(crate) fn write_new(path: &Path, samples: &[f32], format: Format) -> Result<(), ListenError> {
    write_wav(path, samples, format, false)
}

fn write_wav(path: &Path, samples: &[f32], format: Format, replace: bool) -> Result<(), ListenError> {
    let failed = |why: String| ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    };
    if format.file_type != FileType::Wav {
        return Err(ListenError::NotYet {
            why: "only WAV files are written yet: AIFF and FLAC wait on an encoder".into(),
        });
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|why| failed(why.to_string()))?;
    }
    let mut part = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new("."))).map_err(|why| failed(why.to_string()))?;
    let (bits, float) = match format.sample {
        Sample::Int16 => (16, false),
        Sample::Int24 => (24, false),
        Sample::Int32 => (32, false),
        Sample::Float32 => (32, true),
    };
    let spec = hound::WavSpec {
        channels: match format.channels {
            Channels::Mono => 1,
            Channels::Stereo => 2,
        },
        sample_rate: format.sample_rate,
        bits_per_sample: bits,
        sample_format: if float {
            hound::SampleFormat::Float
        } else {
            hound::SampleFormat::Int
        },
    };
    let written = (|| -> Result<(), hound::Error> {
        let mut writer = audio_files::wave::Writer::new(std::io::BufWriter::new(part.as_file_mut()), spec)?;
        let full = |bits: u16| f64::from((1_u32 << (bits - 1)) - 1);
        for &s in samples {
            if float {
                writer.write_sample(s)?;
            } else {
                // Rounded to the nearest step, held to full scale.
                writer.write_sample((f64::from(s).clamp(-1.0, 1.0) * full(bits)).round() as i32)?;
            }
        }
        writer.finalize()
    })();
    written.map_err(|why| failed(why.to_string()))?;
    if replace {
        part.persist(path)
    } else {
        part.persist_noclobber(path)
    }
    .map(drop)
    .map_err(|why| failed(why.error.to_string()))
}

/// A 32-bit float WAV file's samples, interleaved, as [`tapped`] wrote it.
///
/// # Errors
///
/// It couldn't be read.
pub fn read_float(path: &Path) -> Result<Vec<f32>, ListenError> {
    let failed = |why: String| ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    };
    let reader = audio_files::wave::Reader::open(path).map_err(|why| failed(why.to_string()))?;
    reader
        .into_samples::<f32>()
        .collect::<Result<_, _>>()
        .map_err(|why| failed(why.to_string()))
}

/// How many frames a one-pass render plays between reading its taps.
pub const TAPPED_CHUNK: usize = 48_000;

/// Each of `points` over `frames` from `from` seconds, all in one pass of
/// the mix (each point tapped in time with it, as REAPER renders stems),
/// each written as its path in `paths` (32-bit float stereo WAV, whole or
/// not at all), at the mix's rate; and the master that pass played, as
/// `master` when it's given. `Ok(false)`: the mix can't tap them, and
/// nothing was written.
///
/// # Errors
///
/// The mix or the disk failing.
pub fn tapped(
    mix: &dyn Mixdown,
    points: &[render::Point],
    from: f64,
    frames: u64,
    paths: &[PathBuf],
    master: Option<&Path>,
) -> Result<bool, ListenError> {
    // A mix that can't tap them (a point inside Signal, a mix with no
    // taps) has each rendered alone.
    let upto = from + frames as f64 / f64::from(mix.rate());
    let Ok(mut mixing) = mix.start_tapped(points, from, upto, TAPPED_CHUNK) else {
        return Ok(false);
    };
    let failed = |path: &Path, why: String| ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    };
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: mix.rate(),
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    // The points' files, then the master's.
    let paths: Vec<PathBuf> = paths.iter().cloned().chain(master.map(Path::to_path_buf)).collect();
    let paths = paths.as_slice();
    let parts: Vec<PathBuf> = paths.iter().map(|path| path.with_extension("wav.part")).collect();
    let mut writers = Vec::with_capacity(paths.len());
    for (path, part) in paths.iter().zip(&parts) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|why| failed(path, why.to_string()))?;
        }
        writers.push(audio_files::wave::Writer::create(part, spec).map_err(|why| failed(path, why.to_string()))?);
    }
    let written = (|| -> Result<(), ListenError> {
        let mut played = Vec::with_capacity(TAPPED_CHUNK * 2);
        let mut left = frames;
        while left > 0 {
            let now = left.min(TAPPED_CHUNK as u64);
            played.clear();
            mixing.render(now, &mut played).map_err(|why| ListenError::Failed { why })?;
            let mut heard_now = mixing.tapped(now as usize);
            if master.is_some() {
                heard_now.push(std::mem::take(&mut played));
            }
            for ((writer, heard), path) in writers.iter_mut().zip(heard_now).zip(paths) {
                // A tap that heard less (it came in late) is silence before.
                let missing = (now as usize * 2).saturating_sub(heard.len());
                for sample in std::iter::repeat_n(0.0, missing).chain(heard) {
                    writer.write_sample(sample).map_err(|why| failed(path, why.to_string()))?;
                }
            }
            left -= now;
        }
        for (writer, path) in writers.drain(..).zip(paths) {
            writer.finalize().map_err(|why| failed(path, why.to_string()))?;
        }
        if !mixing.losses().is_empty() {
            let report = mixing.losses().join("\n");
            for path in paths {
                let sidecar = path.with_extension("wav.losses.txt");
                std::fs::write(&sidecar, &report).map_err(|why| failed(&sidecar, why.to_string()))?;
            }
        }
        for (part, path) in parts.iter().zip(paths) {
            std::fs::rename(part, path).map_err(|why| failed(path, why.to_string()))?;
        }
        Ok(())
    })();
    if written.is_err() {
        for part in &parts {
            let _ = std::fs::remove_file(part);
        }
    }
    written.map(|()| true)
}

/// The first of `paths` that would take the place of a sound file the song
/// plays: a render named as a track, in the folder its takes are in. The
/// same file under another name (a link, other capitals where the disk
/// makes no difference) is that file.
///
/// # Errors
///
/// [`render::RenderError::OverMedia`], with that path.
pub(crate) fn over_no_media<'a>(song: &render::SongNow, paths: impl IntoIterator<Item = &'a Path>) -> Result<(), ListenError> {
    let there: Vec<(&Path, PathBuf)> = paths
        .into_iter()
        .filter_map(|path| Some((path, path.canonicalize().ok()?)))
        .collect();
    if there.is_empty() {
        return Ok(());
    }
    let played: BTreeSet<PathBuf> = song
        .media
        .iter()
        .filter_map(|source| on_disk(&song.folder, source).canonicalize().ok())
        .collect();
    match there.into_iter().find(|(_, real)| played.contains(real)) {
        Some((path, _)) => Err(ListenError::Render(render::RenderError::OverMedia {
            path: path.display().to_string(),
        })),
        None => Ok(()),
    }
}

/// Every file `request` makes of the song as it is, in order.
///
/// # Errors
///
/// The plan's refusals; a file the song plays in the way; a file type not
/// written yet; the mix or the disk
/// failing; [`ListenError::Cancelled`] when the job was asked to stop (the
/// file being written is left unwritten).
pub fn render(mix: &dyn Mixdown, request: &RenderRequest, work: &mut Work<'_>) -> Result<Vec<RenderedFile>, ListenError> {
    let song = mix.song();
    let files = render::plan(request, song.song()).map_err(ListenError::Render)?;
    let paths: Vec<PathBuf> = files.iter().map(|file| on_disk(&song.folder, &file.path)).collect();
    over_no_media(&song, paths.iter().map(PathBuf::as_path))?;
    if request.format.file_type != FileType::Wav {
        return write(Path::new(""), &[], request.format).map(|()| Vec::new());
    }
    let mut outputs = std::collections::BTreeMap::<&Path, u64>::new();
    for (path, file) in paths.iter().zip(&files) {
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let bytes = outputs.entry(folder).or_default();
        *bytes = bytes.saturating_add(crate::space::wav(file.frames(request.format.sample_rate), request.format));
    }
    for (folder, bytes) in outputs {
        std::fs::create_dir_all(folder).map_err(|why| ListenError::Failed {
            why: format!("{}: {why}", folder.display()),
        })?;
        crate::space::require(folder, bytes).map_err(|why| ListenError::Failed { why })?;
    }
    work.total(files.iter().map(|file| file.frames(mix.rate())).sum());
    let tail_s = f64::from(request.tail_ms) / 1000.0;
    let mut done = Vec::new();
    for (index, file) in files.iter().enumerate() {
        work.file_started(index);
        let at_mix = rendered(mix, &file.hears, file, tail_s, request.tail_until_db, work)?;
        let frames_at_mix = at_mix.len() / 2;
        let frames = if frames_at_mix as u64 == file.frames(mix.rate()) {
            file.frames(request.format.sample_rate) as usize
        } else {
            ((frames_at_mix as f64 * f64::from(request.format.sample_rate) / f64::from(mix.rate())) + 0.5) as usize
        };
        let mut stereo = resample(&at_mix, mix.rate(), request.format.sample_rate, frames)?;
        let mut loudness = measure::loudness(&stereo, request.format.sample_rate);
        let gain_db = render::normalize_db(request.normalize, &loudness);
        if gain_db != 0.0 {
            let gain = 10_f32.powf(gain_db as f32 / 20.0);
            stereo.iter_mut().for_each(|s| *s *= gain);
            loudness = measure::loudness(&stereo, request.format.sample_rate);
        }
        let path = on_disk(&song.folder, &file.path);
        let written = channels(stereo, request.format);
        write(&path, &written, request.format)?;
        let count = match request.format.channels {
            render::Channels::Mono => 1,
            render::Channels::Stereo => 2,
        };
        work.file_written(index, &written, count, request.format.sample_rate);
        done.push(RenderedFile {
            losses: std::mem::take(&mut work.losses),
            path: file.path.clone(),
            frames: frames as u64,
            loudness,
            gain_db,
        });
    }
    Ok(done)
}
