//! A render request made into files: [`render::plan`]'s files, each
//! rendered through a fresh mix of its own ([`Mixdown::start`]), its tail
//! to its end or until silence, converted to the format's rate (rubato's
//! FFT resampler, as media is), to mono if asked, measured, brought to the
//! normalising target, and written in its sample type. A file is written
//! beside its final name and renamed only once whole: a render stopped or
//! failed part way leaves no partial file.
//!
//! Integer renders optionally add triangular dither at the final rounding step.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use render::{
    Channels, FileType, Format, Hears, ListenError, Mixdown, Mixing, PlannedFile, RenderRequest, RenderedFile, Sample, TAIL_QUIET_MS,
};

use crate::{Work, measure};

/// Frames rendered at a time between looks at whether to stop.
pub(crate) const BLOCK: u64 = 8_192;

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
pub(crate) fn pull(mixing: &mut dyn render::Mixing, frames: u64, into: &mut Vec<f32>, work: &mut Work<'_>) -> Result<(), ListenError> {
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

/// A fresh export must hear earlier hits and free-running effects from
/// the same origin as the full song. Keep only one scratch block, and
/// check cancellation while advancing through the unheard prefix.
pub(crate) fn advance_to(
    mix: &mut dyn Mixing,
    from: f64,
    rate: u32,
    mut check: impl FnMut() -> Result<(), ListenError>,
) -> Result<(), ListenError> {
    let mut left = (from * f64::from(rate)).round() as u64;
    let mut scratch = Vec::new();
    while left > 0 {
        check()?;
        let now = left.min(BLOCK);
        scratch.clear();
        mix.render(now, &mut scratch).map_err(|why| ListenError::Failed { why })?;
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
    work.advance(0)?;
    let mut mixing = mix
        .start(hears, file.from.min(0.), upto)
        .map_err(|why| ListenError::Failed { why })?;
    advance_to(&mut *mixing, file.from, rate, || work.advance(0))?;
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
    work.losses = said(&*mixing);
    Ok(samples)
}

/// What a render's report says of `mixing`: what stopped, and what it
/// played without.
pub(crate) fn said(mixing: &(impl Mixing + ?Sized)) -> Vec<String> {
    let mut said = mixing.losses().to_vec();
    said.extend(mixing.warnings());
    said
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
    make_folder(path)?;
    write_audio(path, samples, format, true, false)
}

/// Publish a bounce only if nobody else took this name while it rendered.
pub(crate) fn write_new(path: &Path, samples: &[f32], format: Format) -> Result<(), ListenError> {
    make_folder(path)?;
    write_audio(path, samples, format, false, false)
}

/// The folder `path` goes in, made where there's none.
fn make_folder(path: &Path) -> Result<(), ListenError> {
    path.parent()
        .map_or(Ok(()), connected_drives::make_for_files)
        .map_err(|why| ListenError::Failed { why })
}

fn supported(format: Format) -> bool {
    format.file_type == FileType::Wav || (format.file_type == FileType::Aiff && format.sample != Sample::Float32)
}

/// Uncompressed AIFF. Chunk sizes omit their own even-byte padding.
fn aiff(mut out: impl std::io::Write, spec: hound::WavSpec, samples: &[f32], quantize: impl FnMut(f32) -> i32) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    let width = usize::from(spec.bits_per_sample / 8);
    let bytes = samples
        .len()
        .checked_mul(width)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n <= u32::MAX - 47)
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "AIFF exceeds 4 GiB. Use WAV."))?;
    let frames = bytes / u32::from(spec.channels) / width as u32;
    out.write_all(b"FORM")?;
    out.write_all(&(46 + bytes + (bytes & 1)).to_be_bytes())?;
    out.write_all(b"AIFFCOMM")?;
    out.write_all(&18u32.to_be_bytes())?;
    out.write_all(&spec.channels.to_be_bytes())?;
    out.write_all(&frames.to_be_bytes())?;
    out.write_all(&spec.bits_per_sample.to_be_bytes())?;
    // A positive integer as an extended 80-bit rate with explicit leading bit.
    let rate = u64::from(spec.sample_rate);
    if rate == 0 {
        return Err(Error::new(ErrorKind::InvalidInput, "Zero sample rate"));
    }
    out.write_all(&(16383 + rate.ilog2() as u16).to_be_bytes())?;
    out.write_all(&(rate << rate.leading_zeros()).to_be_bytes())?;
    out.write_all(b"SSND")?;
    out.write_all(&(8 + bytes).to_be_bytes())?;
    out.write_all(&[0; 8])?;
    for sample in samples.iter().copied().map(quantize) {
        out.write_all(&sample.to_be_bytes()[4 - width..])?;
    }
    if bytes & 1 != 0 {
        out.write_all(&[0])?;
    }
    out.flush()
}

/// `samples` as `path`, in a folder that's there: written beside it under a
/// name of its own and on the disk before it takes `path`'s, so a disk that
/// fills up or goes leaves no half file of that name.
fn write_audio(path: &Path, samples: &[f32], format: Format, replace: bool, dither: bool) -> Result<(), ListenError> {
    let failed = |why: String| ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    };
    if !supported(format) {
        return Err(ListenError::NotYet {
            why: "Choose WAV or integer AIFF".into(),
        });
    }
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut part = beside().tempfile_in(folder).map_err(|why| failed(why.to_string()))?;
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
    let mut state = 0x8b7ac923_u32;
    let mut uniform = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f64::from(state) / 4294967296.0
    };
    let limit = f64::from((1u32 << (bits - 1)) - 1);
    let quantize = move |s: f32| {
        let noise = if dither { uniform() - uniform() } else { 0. };
        (f64::from(s) * limit + noise).round().clamp(-limit, limit) as i32
    };
    let out = std::io::BufWriter::new(part.as_file_mut());
    if format.file_type == FileType::Aiff {
        aiff(out, spec, samples, quantize).map_err(|why| failed(why.to_string()))?;
    } else {
        let written = (|| -> Result<(), hound::Error> {
            let mut writer = audio_files::wave::Writer::new(out, spec)?;
            if float {
                for &s in samples {
                    writer.write_sample(s)?;
                }
            } else {
                for value in samples.iter().copied().map(quantize) {
                    writer.write_sample(value)?;
                }
            }
            writer.finalize()
        })();
        written.map_err(|why| failed(why.to_string()))?;
    }
    on_the_disk(part.as_file()).map_err(|why| failed(why.to_string()))?;
    let named = if replace { part.persist(path) } else { named_new(part, path) };
    named.map(drop).map_err(|why| failed(why.error.to_string()))
}

/// How a render is begun: a temporary file is its owner's alone, and what
/// it becomes is for whoever may read the folder, as any new file there.
fn beside() -> tempfile::Builder<'static, 'static> {
    let mut part = tempfile::Builder::new();
    #[cfg(unix)]
    part.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    part
}

/// All of `file` on its disk; a share that can't be asked for that (`EINVAL`,
/// or `ENOTSUP`: 45 on macOS, 95 on Linux) keeps it as it keeps any file.
fn on_the_disk(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all().or_else(|why| {
        let cant_be_asked = cfg!(unix) && matches!(why.raw_os_error(), Some(22 | 45 | 95));
        if cant_be_asked { Ok(()) } else { Err(why) }
    })
}

/// `part` as `path`, which nobody has. A stick's file system may not know
/// how to refuse a name that's taken: then it's looked for.
fn named_new(part: tempfile::NamedTempFile, path: &Path) -> Result<std::fs::File, tempfile::PersistError> {
    part.persist_noclobber(path).or_else(|refused| {
        let taken = refused.error.kind() == ErrorKind::AlreadyExists || path.symlink_metadata().is_ok();
        if taken { Err(refused) } else { refused.file.persist(path) }
    })
}

/// A WAV file's samples, interleaved, whichever kind they are.
pub(crate) fn read_wave(path: &Path) -> Result<Vec<f32>, ListenError> {
    let failed = |why: String| ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    };
    let reader = audio_files::wave::Reader::open(path).map_err(|why| failed(why.to_string()))?;
    let spec = reader.spec();
    if spec.sample_format == hound::SampleFormat::Float {
        return read_float(path);
    }
    let full = (1_i64 << (spec.bits_per_sample - 1)) as f32;
    reader
        .into_samples::<i32>()
        .map(|sample| sample.map(|sample| sample as f32 / full))
        .collect::<Result<_, _>>()
        .map_err(|why| failed(why.to_string()))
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

/// Whether points were rendered in one pass ([`tapped`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnePass {
    Written,
    /// The mix can't tap them: nothing was written.
    Cant {
        why: String,
    },
}

/// How many frames a one-pass render plays between reading its taps.
pub const TAPPED_CHUNK: usize = 48_000;

/// Each of `points` over `frames` from `from` seconds, all in one pass of
/// the mix (each point tapped in time with it, as REAPER renders stems),
/// each written as its path in `paths` (32-bit float stereo WAV, whole or
/// not at all), at the mix's rate; and the master that pass played, as
/// `master` when it's given (without it, only what the points hear plays).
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
    work: &mut Work<'_>,
) -> Result<OnePass, ListenError> {
    work.total(frames);
    // Its turn, before the song is copied: that is work too.
    work.advance(0)?;
    // A mix that can't tap them (a point inside Signal, a mix with no
    // taps) has each rendered alone.
    let upto = from + frames as f64 / f64::from(mix.rate());
    let mut mixing = match mix.start_tapped(points, master.is_some(), from, upto, TAPPED_CHUNK) {
        Ok(mixing) => mixing,
        Err(why) => return Ok(OnePass::Cant { why }),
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
            connected_drives::make_for_files(parent).map_err(|why| ListenError::Failed { why })?;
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
            work.advance(now)?;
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
    written.map(|()| OnePass::Written)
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

/// The files `request` makes of `song`, each under the name it gets. What's
/// there already is never written over, in the song's own `Renders` as
/// anywhere else: a passage has the name of the whole mix, and the next mix
/// the name of the one before. The new ones are `Name (2)`, all with one
/// number.
///
/// # Errors
///
/// The plan's refusals.
pub(crate) fn planned(song: &render::SongNow, request: &RenderRequest) -> Result<Vec<render::PlannedFile>, ListenError> {
    let mut files = render::plan(request, song.song()).map_err(ListenError::Render)?;
    let free = |n: &u32| {
        files
            .iter()
            .all(|file| on_disk(&song.folder, &numbered(&file.path, *n)).symlink_metadata().is_err())
    };
    let n = (1..).find(free).expect("some number is free");
    for file in &mut files {
        file.path = numbered(&file.path, n);
    }
    Ok(files)
}

/// `path` as the `n`th of its name: `Mix.wav`, `Mix (2).wav`.
fn numbered(path: &str, n: u32) -> String {
    match path.rsplit_once('.') {
        Some((name, extension)) if n > 1 => format!("{name} ({n}).{extension}"),
        _ => path.to_owned(),
    }
}

/// The folders `files` go in made ready: there, writable, with the room.
/// Asked before a render starts, so what's in the way is said at once and
/// not once the song has been heard to its end.
///
/// # Errors
///
/// A whole path whose folder's parent isn't there (a drive that's away: its
/// folders are never made in its stead); a folder that can't be made or written to, or is too full.
pub(crate) fn places(song: &render::SongNow, request: &RenderRequest, files: &[render::PlannedFile]) -> Result<(), ListenError> {
    let paths: Vec<PathBuf> = files.iter().map(|file| on_disk(&song.folder, &file.path)).collect();
    let mut outputs = std::collections::BTreeMap::<&Path, u64>::new();
    for (path, file) in paths.iter().zip(files) {
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let bytes = outputs.entry(folder).or_default();
        *bytes = bytes.saturating_add(crate::space::wav(file.frames(request.format.sample_rate), request.format));
    }
    let whole = render::is_whole(&request.naming.folder);
    for (folder, bytes) in outputs {
        if let Some(why) = connected_drives::away_for_files(folder) {
            return Err(ListenError::Failed { why });
        }
        let failed = |why: std::io::Error| ListenError::Failed {
            why: match why.kind() {
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => format!("{} can't be written to", folder.display()),
                _ => format!("{}: {why}", folder.display()),
            },
        };
        if whole && !folder.is_dir() && !folder.parent().is_some_and(Path::is_dir) {
            return Err(failed(std::io::Error::other("there's no such folder")));
        }
        std::fs::create_dir_all(folder).map_err(failed)?;
        crate::space::require(folder, bytes).map_err(|why| ListenError::Failed { why })?;
        takes_files(folder).map_err(failed)?;
    }
    Ok(())
}

/// What to say when something wasn't written in `folder`, which took files
/// before: `why`, unless it has gone or takes none any more, its drive
/// unplugged. Nothing is made in its place.
pub(crate) fn unwritten(folder: &Path, why: ListenError) -> ListenError {
    if why == ListenError::Cancelled || takes_files(folder).is_ok() {
        return why;
    }
    let what = if folder.is_dir() { "can't be written to" } else { "isn't there" };
    ListenError::Failed {
        why: format!("{} {what} any more. Is its drive still connected?", folder.display()),
    }
}

/// Whether a file can be made in `folder`, found out by making one. Its name
/// is this thread's own: several renders may be looking at once.
pub(crate) fn takes_files(folder: &Path) -> std::io::Result<()> {
    let trial = folder.join(format!(".render-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::File::create(&trial)?;
    std::fs::remove_file(trial)
}

/// Every file `request` makes of the song as it is, in order.
///
/// # Errors
///
/// The plan's refusals, and as [`render_planned`].
pub fn render(mix: &dyn Mixdown, request: &RenderRequest, work: &mut Work<'_>) -> Result<Vec<RenderedFile>, ListenError> {
    let song = mix.song();
    let files = planned(&song, request)?;
    render_planned(mix, request, &song, &files, work)
}

/// `files`, the ones [`planned`] for `request` of `song`, in order.
///
/// # Errors
///
/// A file type not written yet; the mix or the disk failing, or gone;
/// [`ListenError::Cancelled`] when the job was asked to stop (the file being
/// written is left unwritten).
pub(crate) fn render_planned(
    mix: &dyn Mixdown,
    request: &RenderRequest,
    song: &render::SongNow,
    files: &[render::PlannedFile],
    work: &mut Work<'_>,
) -> Result<Vec<RenderedFile>, ListenError> {
    if !supported(request.format) {
        return write_audio(Path::new(""), &[], request.format, true, false).map(|()| Vec::new());
    }
    places(song, request, files)?;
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
        write_audio(&path, &written, request.format, false, request.dither)
            .map_err(|why| unwritten(path.parent().unwrap_or(Path::new("")), why))?;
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

/// A render on a shared folder could be read by the one who made it alone.
#[cfg(unix)]
#[test]
fn a_render_can_be_read_by_whoever_reads_the_files_beside_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (render, other) = (dir.path().join("mix.wav"), dir.path().join("other.txt"));
    write_audio(&render, &[0.; 8], Format::default(), true, false).unwrap();
    std::fs::write(&other, "").unwrap();
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode();
    assert_eq!(mode(&render), mode(&other));
}

#[test]
fn triangular_dither_affects_only_integer_prints_and_stays_within_a_step() {
    let dir = tempfile::tempdir().unwrap();
    for sample in [Sample::Int16, Sample::Int24, Sample::Int32, Sample::Float32] {
        let format = Format {
            sample,
            ..Default::default()
        };
        let path = dir.path().join("test.wav");
        write_audio(&path, &[0.; 8192], format, true, true).unwrap();
        let mut file = hound::WavReader::open(&path).unwrap();
        if sample == Sample::Float32 {
            assert!(file.samples::<f32>().all(|s| s.unwrap() == 0.));
        } else {
            let data = file.samples::<i32>().collect::<Result<Vec<_>, _>>().unwrap();
            assert!(data.contains(&1) && data.contains(&-1) && data.iter().all(|x| x.abs() <= 1));
        }
    }
}

#[test]
fn aiff_writes_big_endian_pcm_a_rate_and_even_padding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.aif");
    let format = Format {
        file_type: FileType::Aiff,
        sample: Sample::Int24,
        channels: Channels::Mono,
        sample_rate: 48000,
        ..Default::default()
    };
    write_audio(&path, &[-1., 0., 1.], format, false, false).unwrap();
    let data = std::fs::read(path).unwrap();
    assert_eq!(&data[..4], b"FORM");
    assert_eq!(&data[4..8], &56u32.to_be_bytes());
    assert_eq!(&data[8..16], b"AIFFCOMM");
    assert_eq!(&data[22..26], &3u32.to_be_bytes());
    assert_eq!(&data[28..38], &[0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&data[38..42], b"SSND");
    assert_eq!(&data[54..], &[128, 0, 1, 0, 0, 0, 127, 255, 255, 0]);
}
