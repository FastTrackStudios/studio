//! `studio sync-check <song.rpp> <session folder>`: does the session play
//! each section's audio where the owner's REAPER project says that section
//! is? For every region of the `.rpp` (the truth: his recording and his
//! markers), the engine (offline) is put at the region's start and plays
//! two seconds; what it renders is cross-correlated with the project's
//! reference recording (its first WAV item) around the same time, and the
//! lag is said: 0 ms when the session plays, at the region, the audio the
//! region marks. Also where the session's own region of that name is now.
//!
//! [`lag`] is the pure part, tested with made-up signals.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use project::Project as _;
use studio_engine::Engine;
use transport::{Transport as _, TransportAction};

/// Seconds rendered from each region's start.
const LISTEN: f64 = 2.0;
/// How far either way the audio is looked for, seconds.
const SEARCH: f64 = 1.0;

/// Where `heard` best matches `source`, in samples: the offset into
/// `source` (from `centre`) at which `heard` lines up, searched `search`
/// samples either way; and how well (normalised correlation, 1 the same).
/// Looked for every 8 samples, then sample by sample round the best: made
/// for music, whose energy is well under a sixteenth of the rate.
/// Positive: what's heard is from later in the source than `centre`.
pub fn lag(heard: &[f32], source: &[f32], centre: usize, search: usize) -> Option<(isize, f32)> {
    let n = heard.len();
    let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>().sqrt();
    let heard_energy = energy(heard);
    if n == 0 || heard_energy <= f32::EPSILON {
        return None;
    }
    let mut best: Option<(isize, f32)> = None;
    // Coarse every 8 samples, then fine round the best.
    let score = |shift: isize| -> Option<f32> {
        let start = centre as isize + shift;
        if start < 0 || start as usize + n > source.len() {
            return None;
        }
        let window = &source[start as usize..start as usize + n];
        let dot: f32 = heard.iter().zip(window).map(|(a, b)| a * b).sum();
        let e = energy(window);
        (e > f32::EPSILON).then(|| dot / (heard_energy * e))
    };
    let search = search as isize;
    let mut shift = -search;
    while shift <= search {
        if let Some(s) = score(shift)
            && best.is_none_or(|(_, b)| s > b)
        {
            best = Some((shift, s));
        }
        shift += 8;
    }
    let (coarse, _) = best?;
    for shift in coarse - 8..=coarse + 8 {
        if let Some(s) = score(shift)
            && best.is_none_or(|(_, b)| s > b)
        {
            best = Some((shift, s));
        }
    }
    best
}

fn mono(samples: &[f32], channels: usize) -> Vec<f32> {
    samples
        .chunks(channels.max(1))
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect()
}

fn read_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let mut reader =
        audio_files::wave::Reader::from_stream(std::io::Cursor::new(bytes), Path::new("render")).map_err(|why| why.to_string())?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().map_err(|why| why.to_string())?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 / scale))
                .collect::<Result<_, _>>()
                .map_err(|why| why.to_string())?
        }
    };
    Ok((mono(&samples, usize::from(spec.channels)), spec.sample_rate))
}

/// The check, as a table. `engine` is an offline one, `rpp` the owner's
/// project, `folder` the session made from it; `playing_on`, each region
/// sought while the transport plays on (as a window's press on a marker),
/// else stopped, put there and started.
///
/// # Errors
///
/// A file that doesn't read, the session that doesn't open.
pub fn run(engine: &Engine, rpp: &Path, folder: &Path, playing_on: bool) -> Result<String, String> {
    let text = std::fs::read_to_string(rpp).map_err(|why| format!("{}: {why}", rpp.display()))?;
    let project = rpp::parse_project_text(&text).map_err(|why| format!("{}: {why}", rpp.display()))?;
    let base = rpp.parent().unwrap_or(Path::new("."));
    // The reference: the first item playing a WAV, where it sits.
    let (position, file) = project
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .find_map(|item| {
            let source = item.takes.first()?.source.as_ref()?;
            source
                .file_path
                .to_ascii_lowercase()
                .ends_with(".wav")
                .then(|| (item.position, base.join(&source.file_path)))
        })
        .ok_or("no WAV item in the project")?;
    let (source, source_rate) = read_wav(&std::fs::read(&file).map_err(|why| format!("{}: {why}", file.display()))?)?;
    let mut regions: Vec<(String, f64)> = project
        .markers_regions
        .regions
        .iter()
        .map(|r| (r.name.clone(), r.position))
        .collect();
    regions.sort_by(|a, b| a.1.total_cmp(&b.1));
    engine.open(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let _ = engine.transport.execute(TransportAction::SetMetronome { on: false });
    let session = engine.project.state();
    let rate = f64::from(engine.config.rate.hz());
    // The recording at the engine's rate (linear: enough to find a lag).
    let source = if (rate - f64::from(source_rate)).abs() > 0.5 {
        let step = f64::from(source_rate) / rate;
        let n = (source.len() as f64 / step) as usize;
        (0..n)
            .map(|i| {
                let at = i as f64 * step;
                let (k, f) = (at as usize, (at.fract()) as f32);
                let a = source.get(k).copied().unwrap_or(0.0);
                a + (source.get(k + 1).copied().unwrap_or(a) - a) * f
            })
            .collect()
    } else {
        source
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} against {} ({}):",
        folder.display(),
        rpp.display(),
        PathBuf::from(&file)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    let _ = writeln!(out, "| region | at (RPP) | session's region | audio heard there, off by | match |");
    let _ = writeln!(out, "|---|---:|---:|---:|---:|");
    for (name, at) in regions.iter().filter(|(name, _)| !name.trim().is_empty()) {
        let theirs = session
            .marks
            .regions()
            .iter()
            .filter(|r| r.name.eq_ignore_ascii_case(name))
            .map(|r| r.start)
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()));
        if playing_on {
            // As a window does it: the transport playing, a seek (the
            // marker clicked), the play going on from there.
            if !engine.transport.state().playing {
                engine.transport.execute(TransportAction::Play).map_err(|why| why.to_string())?;
                let _ = engine.render_wav(u64::from(engine.config.block_frames) * 8);
            }
            engine
                .transport
                .execute(TransportAction::Seek { seconds: *at })
                .map_err(|why| why.to_string())?;
        } else {
            let _ = engine.transport.execute(TransportAction::Stop);
            engine
                .transport
                .execute(TransportAction::SeekNow { seconds: *at })
                .map_err(|why| why.to_string())?;
            engine.transport.execute(TransportAction::Play).map_err(|why| why.to_string())?;
        }
        // A block for the play to take effect, then the listening.
        let _ = engine.render_wav(u64::from(engine.config.block_frames));
        let started = {
            let state = engine.transport.state();
            state.rate.seconds(state.position_at(engine.transport.now())).0
        };
        let wav = engine.render_wav((LISTEN * rate) as u64).map_err(|why| why.to_string())?;
        let (heard, _) = read_wav(&wav)?;
        let centre = ((started - position) * rate).round();
        let found = (centre >= 0.0)
            .then(|| lag(&heard, &source, centre as usize, (SEARCH * rate) as usize))
            .flatten();
        let _ = writeln!(
            out,
            "| {name} | {at:.3} | {} | {} | {} |",
            theirs.map_or_else(|| "none".into(), |s| format!("{s:.3} ({:+.3})", s - at)),
            found.map_or_else(
                || "silent / before the recording".into(),
                |(lag, _)| format!("{:+.1} ms", lag as f64 / rate * 1e3)
            ),
            found.map_or_else(String::new, |(_, score)| format!("{score:.2}")),
        );
    }
    let _ = engine.transport.execute(TransportAction::Stop);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::lag;

    /// Noise with its energy low, as music's is (a 32-sample average:
    /// under about 1.5 kHz at 48 kHz): what the coarse search is made for.
    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        let white: Vec<f32> = (0..n + 32)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32) - 0.5
            })
            .collect();
        white.windows(32).take(n).map(|w| w.iter().sum::<f32>() / 32.0).collect()
    }

    #[test]
    fn what_is_heard_where_the_source_has_it_is_off_by_nothing() {
        let source = noise(48_000, 7);
        let heard = source[20_000..24_000].to_vec();
        assert_eq!(lag(&heard, &source, 20_000, 4_000).map(|(l, _)| l), Some(0));
    }

    #[test]
    fn audio_from_later_in_the_source_is_off_by_that_much() {
        let source = noise(48_000, 9);
        let heard = source[21_234..25_234].to_vec();
        let (shift, score) = lag(&heard, &source, 20_000, 4_000).unwrap();
        assert_eq!(shift, 1_234);
        assert!(score > 0.99);
        let earlier = source[19_000..23_000].to_vec();
        assert_eq!(lag(&earlier, &source, 20_000, 4_000).map(|(l, _)| l), Some(-1_000));
    }

    #[test]
    fn silence_has_no_lag() {
        assert_eq!(lag(&[0.0; 100], &noise(1_000, 3), 100, 50), None);
    }
}
