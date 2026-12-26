//! A song read for the Arrangement view, with no engine: its session text
//! parsed (`session-text`) into its base (`song-base-project`), its
//! markers, and its reference's peaks. The song library is the show's and
//! is only ever read: peaks come from the caches beside the media or the
//! session's own `Peaks/`, and peaks made from a WAV are cached in
//! Signal's home, never in the song's folder. And the cue sheet written
//! back, a backup of it kept first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use media::MediaPeaks;
use rpp::reapeaks::{PeaksBuilder, ReaPeaks};
use rpp::sessionpeaks;
use signal_arrangement_view::SongOnDisk;
use signal_cues::{Cue, CueSheet};
use timeline_lanes::bands::Marker;

/// Where peaks made here are kept, in Signal's home.
pub const PEAKS: &str = "arrangement-peaks";

/// The song whose session is `session` (a song folder's `.session`), its
/// reference's peaks found from `folder` or made into `home`.
///
/// # Errors
///
/// The session doesn't read.
pub fn song_on_disk(session: &Path, home: &Path) -> Result<SongOnDisk, String> {
    let text = std::fs::read_to_string(session).map_err(|why| format!("{}: {why}", session.display()))?;
    let project = session_text::from_text(&text).map_err(|why| format!("{}: {why}", session.display()))?;
    let base = song_base_project::base_of(&project);
    let markers = project
        .marks
        .markers()
        .iter()
        .map(|marker| Marker {
            name: marker.name.clone(),
            at: marker.at,
            colour: marker.color,
        })
        .collect();
    let folder = session.parent().unwrap_or(Path::new("."));
    let mut peaks = HashMap::new();
    for reference in &base.reference {
        if peaks.contains_key(&reference.source) {
            continue;
        }
        if let Some(found) = peaks_of(folder, &reference.source, home) {
            peaks.insert(reference.source.clone(), Arc::new(found));
        }
    }
    Ok(SongOnDisk { base, markers, peaks })
}

/// Where `session`'s marker `name` is, seconds: no peaks read or made, as
/// Play waits for it.
#[must_use]
pub fn marker_at(session: &Path, name: &str) -> Option<f64> {
    let text = std::fs::read_to_string(session).ok()?;
    let project = session_text::from_text(&text).ok()?;
    let marker = project
        .marks
        .markers()
        .iter()
        .find(|marker| marker.name == name)
        .map(|marker| marker.at);
    marker
}

/// Media `source`'s peaks: a current cache beside it (ours or REAPER's),
/// the session's own, one made here before; else made from the file (a
/// WAV) into `home`. With the file gone, any of the caches as they are.
fn peaks_of(folder: &Path, source: &str, home: &Path) -> Option<MediaPeaks> {
    let media = folder.join(source);
    let carried = peak_store::carried_path(folder, source);
    let kept = peak_store::carried_path(&home.join(PEAKS), source);
    let caches = sessionpeaks::candidates(&media).into_iter().chain([carried, kept.clone()]);
    let found = if media.is_file() {
        caches
            .filter_map(|path| ReaPeaks::read(&path).ok())
            .find(|peaks| sessionpeaks::is_current(peaks, &media))
            .or_else(|| made(&media, &kept))
    } else {
        caches.filter_map(|path| ReaPeaks::read(&path).ok()).next()
    };
    found.map(|peaks| peak_store::peaks_of(&peaks))
}

/// The peaks of the WAV at `media`, read a piece at a time, kept at `kept`.
fn made(media: &Path, kept: &Path) -> Option<ReaPeaks> {
    let mut reader = hound::WavReader::open(media).ok()?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let mut builder = PeaksBuilder::new(channels, spec.sample_rate);
    let mut piece = Vec::with_capacity(65_536 * channels);
    let scale = match spec.sample_format {
        hound::SampleFormat::Float => 1.0,
        hound::SampleFormat::Int => 1.0 / (1_u64 << (spec.bits_per_sample.saturating_sub(1))) as f32,
    };
    let push = |sample: f32, piece: &mut Vec<f32>, builder: &mut PeaksBuilder| {
        piece.push(sample);
        if piece.len() == piece.capacity() {
            builder.push_interleaved(piece);
            piece.clear();
        }
    };
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for sample in reader.samples::<f32>() {
                push(sample.ok()?, &mut piece, &mut builder);
            }
        }
        hound::SampleFormat::Int => {
            for sample in reader.samples::<i32>() {
                push(sample.ok()? as f32 * scale, &mut piece, &mut builder);
            }
        }
    }
    builder.push_interleaved(&piece);
    let mut peaks = builder.finish();
    peaks.source_stamp = sessionpeaks::media_stamp(media).unwrap_or(0);
    if let Some(parent) = kept.parent()
        && std::fs::create_dir_all(parent).is_ok()
        && let Err(why) = peaks.write(kept)
    {
        tracing::warn!(path = %kept.display(), %why, "signal: the arrangement's peaks weren't kept");
    }
    Some(peaks)
}

/// Where set `set`'s follow table (`<setlists>/<set>.arrangement.json`,
/// as `studio follow-table` writes it) starts entry `entry`'s song in its
/// session, seconds; none without a table, or the entry not in it.
#[must_use]
pub fn table_start(setlists: &Path, set: &str, entry: u64) -> Option<f64> {
    let text = std::fs::read_to_string(setlists.join(format!("{set}.arrangement.json"))).ok()?;
    let table: transport_link::Arrangement = serde_json::from_str(&text).ok()?;
    table.songs.iter().find(|song| song.entry == entry).map(|song| song.session_start)
}

/// `sheet` with song `title`'s cues `cues` (under the title it has there,
/// any case; else `title`).
#[must_use]
pub fn with_cues(sheet: &CueSheet, title: &str, cues: Vec<Cue>) -> CueSheet {
    let mut next = sheet.clone();
    let key = next
        .songs
        .keys()
        .find(|name| name.as_str() == title)
        .or_else(|| next.songs.keys().find(|name| name.eq_ignore_ascii_case(title)))
        .cloned();
    next.songs.insert(key.unwrap_or_else(|| title.to_owned()), cues);
    next
}

/// `sheet` written to `path`, through a file beside it renamed over it;
/// with `backup`, what was there copied to `<path>.bak-<unix seconds>`
/// first (returned).
///
/// # Errors
///
/// The backup or the sheet couldn't be written.
pub fn write_sheet(path: &Path, sheet: &CueSheet, backup: bool) -> Result<Option<PathBuf>, String> {
    let backed = if backup && path.is_file() {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".bak-{seconds}"));
        let to = PathBuf::from(name);
        std::fs::copy(path, &to).map_err(|why| format!("the cue sheet's backup {}: {why}", to.display()))?;
        Some(to)
    } else {
        None
    };
    let mut text = Vec::new();
    let mut writer = serde_json::Serializer::with_formatter(&mut text, serde_json::ser::PrettyFormatter::with_indent(b" "));
    serde::Serialize::serialize(sheet, &mut writer).map_err(|why| why.to_string())?;
    text.push(b'\n');
    let mut beside = path.as_os_str().to_owned();
    beside.push(".writing");
    let beside = PathBuf::from(beside);
    std::fs::write(&beside, &text).map_err(|why| format!("the cue sheet {}: {why}", beside.display()))?;
    std::fs::rename(&beside, path).map_err(|why| format!("the cue sheet {}: {why}", path.display()))?;
    Ok(backed)
}

#[cfg(test)]
mod tests;
