//! Delivery from the native float bounce. Only the last conversion to PCM adds noise.
use crate::{files, measure};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tags {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub isrc: String,
    pub track: u32,
}

#[derive(Debug, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<String>,
    pub path: PathBuf,
    pub tags: Tags,
    pub bits: u16,
    pub rate: u32,
    pub frames: usize,
    pub seconds: f64,
    pub gain_db: f64,
    pub loudness: render::Loudness,
    pub clips: u64,
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend(name);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0)
    }
}

fn metadata(tags: &Tags) -> Vec<u8> {
    let mut info = b"INFO".to_vec();
    let mut frames = Vec::new();
    for (key, id, value) in [
        (b"INAM", b"TIT2", &tags.title),
        (b"IART", b"TPE1", &tags.artist),
        (b"IPRD", b"TALB", &tags.album),
        (b"ITRK", b"TRCK", &tags.track.to_string()),
        (b"ISRC", b"TSRC", &tags.isrc),
    ] {
        if value.is_empty() || (key == b"ITRK" && tags.track == 0) {
            continue;
        }
        let mut text = value.as_bytes().to_vec();
        text.push(0);
        chunk(&mut info, key, &text);
        // ID3v2.3 UTF-16 with BOM. INFO ISRC alone can mean the recording source.
        let mut utf = vec![1, 255, 254];
        utf.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        frames.extend_from_slice(id);
        frames.extend((utf.len() as u32).to_be_bytes());
        frames.extend([0, 0]);
        frames.extend(utf);
    }
    let mut id3 = b"ID3\x03\0\0".to_vec();
    id3.extend([21, 14, 7, 0].map(|shift| ((frames.len() >> shift) & 127) as u8));
    id3.extend(frames);
    let mut out = vec![];
    chunk(&mut out, b"LIST", &info);
    chunk(&mut out, b"id3 ", &id3);
    out
}

struct Noise(u64);
impl Noise {
    fn uniform(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        f64::from((x >> 32) as u32) / 4294967296.
    }
}

fn quantize(audio: &mut [f32], bits: u16, track: u32, gain: f64) -> Result<(), String> {
    let scale = 1i32 << (bits - 1);
    let mut noise = Noise(0x7fa7c15a12e34bcd ^ u64::from(track));
    for s in audio {
        let code = (f64::from(*s) * gain * f64::from(scale) + (noise.uniform() - noise.uniform())).round() as i32;
        if !(-scale..scale).contains(&code) {
            return Err("Master would clip".into());
        }
        *s = code as f32 / scale as f32;
    }
    Ok(())
}

// Integer codes up to 24 bits are exactly representable in f32.
fn encode(file: &mut NamedTempFile, audio: &[f32], rate: u32, bits: u16, tags: &Tags) -> Result<(), String> {
    let extra = metadata(tags);
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: bits,
        sample_format: hound::SampleFormat::Int,
    };
    let err = |e: hound::Error| e.to_string();
    let mut writer = audio_files::wave::Writer::new(BufWriter::new(&mut *file), spec).map_err(err)?;
    let scale = 1i32 << (bits - 1);
    for &s in audio {
        writer.write_sample((s * scale as f32) as i32).map_err(err)?;
    }
    writer.finish_with(&extra).map_err(err)
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}
/// A native-rate, stereo, float mix from Bounce.
pub fn deliver(input: &Path, folder: &Path, tags: &Tags, ceiling: f64) -> Result<Vec<Report>, String> {
    let reader = audio_files::wave::Reader::open(input).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels != 2 || spec.sample_format != hound::SampleFormat::Float || !render::SAMPLE_RATES.contains(&spec.sample_rate) {
        return Err("Choose a stereo 32-bit float bounce at project rate".into());
    }
    let audio = reader
        .into_samples::<f32>()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    masters(&audio, spec.sample_rate, folder, tags, ceiling)
}

fn masters(audio: &[f32], rate: u32, folder: &Path, tags: &Tags, ceiling: f64) -> Result<Vec<Report>, String> {
    if tags.track == 0 {
        return Err("Track number: 1 or higher".into());
    }
    program(audio, rate, folder, tags, ceiling, &[])
}

struct Song {
    losses: Vec<String>,
    tags: Tags,
    frames: std::ops::Range<usize>,
}

/// Why a master can't carry `tags`: the one that's wrong, by its name.
fn validate(tags: &Tags) -> Result<(), String> {
    if tags.title.trim().is_empty() {
        return Err("Type the title".into());
    }
    for (name, text) in [
        ("Title", &tags.title),
        ("Album", &tags.album),
        ("Artist", &tags.artist),
        ("ISRC", &tags.isrc),
    ] {
        if text.len() > 4096 || text.contains(char::is_control) {
            return Err(format!("{name}: one line of text, no longer than 4096 characters"));
        }
    }
    let code = |(i, b): (usize, u8)| match i {
        0..2 => b.is_ascii_uppercase(),
        2..5 => b.is_ascii_uppercase() || b.is_ascii_digit(),
        _ => b.is_ascii_digit(),
    };
    if !(tags.isrc.is_empty() || tags.isrc.len() == 12 && tags.isrc.bytes().enumerate().all(code)) {
        return Err("ISRC: 12 letters and digits, as in USABC2600001".into());
    }
    Ok(())
}

/// Export the exact preparation used by the monitor. The reference follows
/// the programme in memory and is never part of either output.
pub fn export_album(
    prepared: &crate::album::Prepared,
    folder: &Path,
    name: &str,
    artist: &str,
    ceiling: f64,
) -> Result<Vec<Report>, String> {
    export_album_progress(prepared, folder, name, artist, ceiling, |_, _| {})
}

pub fn export_album_progress(
    prepared: &crate::album::Prepared,
    folder: &Path,
    name: &str,
    artist: &str,
    ceiling: f64,
    progress: impl FnMut(usize, usize),
) -> Result<Vec<Report>, String> {
    let album = Tags {
        track: 0,
        title: name.into(),
        album: name.into(),
        artist: artist.into(),
        isrc: String::new(),
    };
    let songs: Vec<_> = prepared
        .songs()
        .enumerate()
        .map(|(i, (stats, frames))| Song {
            losses: stats
                .losses
                .iter()
                .cloned()
                .chain(stats.unavailable.iter().map(|(slot, name)| match slot {
                    Some(_) => format!("Master: {name} isn't running, its sound passes through"),
                    None => name.clone(),
                }))
                .map(|loss| format!("{} · {loss}", stats.title))
                .collect(),
            tags: Tags {
                track: i as u32 + 1,
                title: stats.title.clone(),
                album: name.into(),
                artist: if stats.artist.is_empty() {
                    artist.into()
                } else {
                    stats.artist.clone()
                },
                isrc: stats.isrc.clone(),
            },
            frames,
        })
        .collect();
    if songs.is_empty() {
        return Err("Prepare the album first".into());
    }
    writing(prepared.samples(), prepared.rate(), folder, &album, ceiling, &songs, progress)
}

fn program(audio: &[f32], rate: u32, folder: &Path, tags: &Tags, ceiling: f64, songs: &[Song]) -> Result<Vec<Report>, String> {
    writing(audio, rate, folder, tags, ceiling, songs, |_, _| {})
}
fn writing(
    audio: &[f32],
    rate: u32,
    folder: &Path,
    tags: &Tags,
    ceiling: f64,
    songs: &[Song],
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Report>, String> {
    if !folder.is_absolute() {
        return Err("Output folder: its whole path, from /".into());
    }
    if !(-20.0..=0.).contains(&ceiling) {
        return Err("Ceiling: −20 to 0 dBTP".into());
    }
    validate(tags)?;
    for song in songs {
        validate(&song.tags).map_err(|why| format!("Song {}: {why}", song.tags.track))?;
    }
    if audio.is_empty() || audio.len() % 2 != 0 || audio.iter().any(|s| !s.is_finite()) {
        return Err("Invalid master samples".into());
    }
    connected_drives::make_for_files(folder)?;
    // Both editions and their splits are staged together, with a report for each.
    let bytes = std::iter::once(audio.len() / 2)
        .chain(songs.iter().map(|song| song.frames.len()))
        .fold(0u64, |total, frames| {
            let frames = frames as u64;
            let cd = frames.saturating_mul(44100).div_ceil(u64::from(rate));
            total
                .saturating_add(frames.saturating_mul(6))
                .saturating_add(cd.saturating_mul(4))
                .saturating_add(4 * 4096)
        });
    crate::space::require(folder, bytes)?;
    let mut staged = Vec::new();
    let mut reports = Vec::new();
    let total = 2 * (songs.len() + 1);
    for (bits, to) in [(24, rate), (16, 44100)] {
        progress(reports.len() + 1, total);
        let convert = |frame: usize| ((frame as u64 * u64::from(to) + u64::from(rate) / 2) / u64::from(rate)) as usize;
        let frames = convert(audio.len() / 2);
        let mut samples = files::resample(audio, rate, to, frames).map_err(|e| format!("{e:?}"))?;
        // One gain for the entire programme. Every split uses its exact
        // slice of the final PCM, including the same dither and filter tails.
        let before = measure::loudness(&samples, to);
        let gain_db = (ceiling - 0.2 - before.true_peak_dbtp.max(before.peak_dbfs)).min(0.);
        quantize(&mut samples, bits, tags.track, 10f64.powf(gain_db / 20.))?;
        let splits = songs.iter().map(|s| (&s.tags, convert(s.frames.start)..convert(s.frames.end)));
        for (part, range) in std::iter::once((tags, 0..frames)).chain(splits) {
            progress(reports.len() + 1, total);
            let pcm = samples
                .get(range.start * 2..range.end * 2)
                .filter(|s| !s.is_empty())
                .ok_or("Invalid song range")?;
            let title = render::safe_name(&part.title);
            let base = if part.track == 0 {
                format!("Album {title}")
            } else {
                format!("{:02} {title}", part.track)
            };
            let path = folder.join(format!("{base} {bits}-{to}.wav"));
            let report = path.with_extension("json");
            if path.try_exists().map_err(io)? || report.try_exists().map_err(io)? {
                return Err(format!("Output already exists for {}", path.display()));
            }
            if part.track == 0 {
                let sheet = path.with_extension("cue");
                if sheet.try_exists().map_err(io)? {
                    return Err(format!("{} already exists", sheet.display()));
                }
                let mut tmp = NamedTempFile::new_in(folder).map_err(io)?;
                tmp.write_all(cue(songs, rate, &path, &tags.title, &tags.artist)?.as_bytes())
                    .map_err(io)?;
                staged.push((tmp, sheet));
            }
            let mut wav = NamedTempFile::new_in(folder).map_err(io)?;
            encode(&mut wav, pcm, to, bits, part)?;
            let loudness = measure::loudness(pcm, to);
            if loudness.true_peak_dbtp.max(loudness.peak_dbfs) > ceiling {
                return Err(format!("Final PCM exceeds ceiling on {title}"));
            }
            let result = Report {
                losses: songs
                    .iter()
                    .filter(|s| part.track == 0 || part.track == s.tags.track)
                    .flat_map(|s| s.losses.iter().cloned())
                    .collect(),
                path: path.clone(),
                tags: part.clone(),
                bits,
                rate: to,
                frames: range.len(),
                seconds: range.len() as f64 / f64::from(to),
                gain_db,
                loudness,
                clips: 0,
            };
            let mut json = NamedTempFile::new_in(folder).map_err(io)?;
            serde_json::to_writer_pretty(&mut json, &result).map_err(|e| e.to_string())?;
            staged.extend([(wav, path), (json, report)]);
            reports.push(result);
        }
    }
    for (file, path) in staged {
        file.persist_noclobber(path).map_err(|e| e.to_string())?;
    }
    Ok(reports)
}
/// Cue sheets count 75 sectors a second. Round absolute positions once
/// rather than accumulating rounded song and gap lengths.
fn sector(frame: usize, rate: u32) -> u64 {
    (frame as u64 * 75 + u64::from(rate) / 2) / u64::from(rate)
}
fn position(sector: u64) -> String {
    format!("{:02}:{:02}:{:02}", sector / 4500, sector / 75 % 60, sector % 75)
}

fn cue(songs: &[Song], rate: u32, file: &Path, name: &str, artist: &str) -> Result<String, String> {
    let quote = |s: &str| s.replace('"', "'");
    let filename = file.file_name().and_then(|n| n.to_str()).ok_or("Invalid WAV name")?;
    let mut text = format!(
        "PERFORMER \"{}\"\nTITLE \"{}\"\nFILE \"{filename}\" WAVE\n",
        quote(artist),
        quote(name)
    );
    let mut last = 0;
    let mut previous = None;
    for (index, Song { tags: stats, frames, .. }) in songs.iter().enumerate() {
        let start = sector(frames.start, rate);
        if index >= 99 || previous.is_some_and(|p| start <= p) {
            return Err("Cue sheet needs up to 99 distinct track positions".into());
        }
        text.push_str(&format!(
            "  TRACK {:02} AUDIO\n    TITLE \"{}\"\n    PERFORMER \"{}\"\n",
            index + 1,
            quote(&stats.title),
            quote(if stats.artist.is_empty() { artist } else { &stats.artist })
        ));
        if !stats.isrc.is_empty() {
            text.push_str(&format!("    ISRC {}\n", stats.isrc))
        }
        if last < start {
            text.push_str(&format!("    INDEX 00 {}\n", position(last)));
        }
        text.push_str(&format!("    INDEX 01 {}\n", position(start)));
        last = sector(frames.end, rate);
        previous = Some(start);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delivery_checks_pcm_and_refuses_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let tags = Tags {
            title: "Test".into(),
            album: "Album".into(),
            artist: "Artist".into(),
            track: 1,
            isrc: "USABC2600001".into(),
        };
        let audio: Vec<_> = (0..48000).flat_map(|i| [1.4 * (i as f32 * 0.15).sin(), 0.]).collect();
        let out = masters(&audio, 48000, dir.path(), &tags, -1.).unwrap();
        for r in &out {
            let mut wav = hound::WavReader::open(&r.path).unwrap();
            assert_eq!(wav.duration(), r.rate);
            assert_eq!(wav.spec().bits_per_sample, r.bits);
            let samples: Vec<_> = wav
                .samples::<i32>()
                .map(|s| s.unwrap() as f32 / (1 << (r.bits - 1)) as f32)
                .collect();
            assert_eq!(measure::loudness(&samples, r.rate), r.loudness);
            assert!(r.loudness.true_peak_dbtp <= -1.);
            let nonzero = samples.iter().skip(1).step_by(2).filter(|s| **s != 0.).count();
            assert!((0.23..0.27).contains(&(nonzero as f64 / r.rate as f64)));
        }
        assert!(masters(&audio, 48000, dir.path(), &tags, -1.).is_err());
        let gone = Path::new("/mnt/A drive that never was/Album");
        assert_eq!(
            masters(&audio, 48000, gone, &tags, -1.).unwrap_err(),
            "The drive “A drive that never was” isn’t connected: /mnt/A drive that never was/Album"
        );
        assert!(!gone.exists());
    }
    #[test]
    fn a_refused_delivery_names_the_field_that_is_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let good = Tags {
            title: "Test".into(),
            album: "Album".into(),
            artist: "Artist".into(),
            track: 1,
            isrc: "USABC2600001".into(),
        };
        let refused = |change: &dyn Fn(&mut Tags), folder: &Path, ceiling: f64| {
            let mut tags = good.clone();
            change(&mut tags);
            masters(&[0.1; 96], 48000, folder, &tags, ceiling).unwrap_err()
        };
        let there = dir.path();
        for (why, names) in [
            (refused(&|t| t.track = 0, there, -1.), "Track number"),
            (refused(&|t| t.title.clear(), there, -1.), "title"),
            (refused(&|t| t.artist = "Two\nlines".into(), there, -1.), "Artist"),
            (refused(&|t| t.isrc = "US-ABC".into(), there, -1.), "ISRC"),
            (refused(&|_| {}, Path::new("Masters"), -1.), "Output folder"),
            (refused(&|_| {}, there, 3.), "Ceiling"),
        ] {
            assert!(why.contains(names), "{names}: {why}");
        }
        assert_eq!(std::fs::read_dir(there).unwrap().count(), 0, "and nothing is written");
    }
    #[test]
    fn delivery_cues_and_splits_share_the_final_pcm() {
        let root = tempfile::tempdir().unwrap();
        let tags = |track| Tags {
            title: format!("Part {track}"),
            artist: "Test".into(),
            album: "Sequence".into(),
            isrc: String::new(),
            track,
        };
        let songs = [
            Song {
                losses: vec![],
                tags: tags(1),
                frames: 0..48000,
            },
            Song {
                losses: vec![],
                tags: tags(2),
                frames: 57600..105600,
            },
        ];
        let mut audio = vec![0.; 105600 * 2];
        for (i, frame) in audio.chunks_exact_mut(2).enumerate() {
            if !(48000..57600).contains(&i) {
                frame.fill(0.4 * (i as f32 * 0.1).sin());
            }
        }
        let out = program(&audio, 48000, root.path(), &tags(0), -1., &songs).unwrap();
        let read = |r: &Report| {
            hound::WavReader::open(&r.path)
                .unwrap()
                .samples::<i32>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(out.len(), 6);
        for files in out.chunks_exact(3) {
            let sheet = std::fs::read_to_string(files[0].path.with_extension("cue")).unwrap();
            assert!(sheet.contains("INDEX 00 00:01:00\n    INDEX 01 00:01:15"));
            let full = read(&files[0]);
            let size = files[0].rate as usize * 2;
            assert_eq!(&full[..size], read(&files[1]));
            assert_eq!(&full[full.len() - size..], read(&files[2]));
        }
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join(out[3].path.file_name().unwrap()).with_extension("cue");
        std::fs::write(&existing, b"mine").unwrap();
        assert!(program(&audio, 48000, dir.path(), &tags(0), -1., &songs).is_err());
        assert_eq!(std::fs::read(existing).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
