//! A song analysed for agents from its tracks' stems ([`render::Stems`],
//! read from the items' files, never a rendered mix): each stem cut into
//! hops of [`HOP`] samples, each hop's power, brightness and whether it
//! starts a hit; then gathered on the beat grid in half beats.
//!
//! - **Energy**: a half beat's mean power, dBFS.
//! - **Brightness**: a hop's mean frequency from its first difference's
//!   power against its own (`f = R/π · asin(√(D/P)/2)`, exact for a sine;
//!   for a mix, its power-weighted mean frequency): a spectral centroid's
//!   stand-in with no FFT, gathered weighted by power.
//! - **Hits**: a hop whose level rises over the four before it by
//!   [`HIT_RISE_DB`] or more, the most of its neighbours, louder than
//!   [`HIT_FLOOR_DB`], [`HIT_GAP_S`] after the last; strength from its
//!   rise and its level.

use marker::Region;
use render::{
    AnalyzeSong, QUIET_DB, SectionAnalysis, SectionContent, SectionLevel, SectionTrack, SectionsMeasured, SongAnalysis, Stems, TrackCurves,
    TrackSummary, section_contents, sung_name,
};
use track::TrackId;

/// The rate stems are read at for analysis: brightness up to 11 kHz.
pub const RATE: u32 = 22_050;
/// Samples a hop: about 11.6 ms at [`RATE`].
pub const HOP: usize = 256;
/// A hit rises at least this much over the hops before it, dB.
pub const HIT_RISE_DB: f64 = 6.0;
/// A hit is louder than this, dBFS.
pub const HIT_FLOOR_DB: f64 = -50.0;
/// What a rise is measured from at the quietest, dBFS: a hit out of silence
/// rises from here.
const BEFORE_DB: f64 = -60.0;
/// Hits on one track at least this far apart, seconds.
pub const HIT_GAP_S: f64 = 0.06;
/// A beat a track is louder than this in, it plays in, dBFS.
pub const PLAYS_DB: f64 = -60.0;
/// A sung half beat is louder than this, dBFS.
pub const SUNG_DB: f64 = -45.0;

/// One track, in half beats.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Track {
    pub track: TrackId,
    pub name: String,
    /// Mean power of each half beat.
    pub power: Vec<f64>,
    /// The loudest hop's power in each half beat.
    pub peak: Vec<f64>,
    /// Power-weighted brightness of each half beat, Hz.
    pub bright: Vec<f64>,
    /// Each hit: its beat and strength.
    pub hits: Vec<(f64, f32)>,
}

/// A song analysed: the half-beat grid and each track on it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Analysed {
    /// Where each half beat starts, seconds, and the last one's end.
    pub halves: Vec<f64>,
    pub tracks: Vec<Track>,
}

/// The file a song's analysis is kept in: beside its session, `<title>.analysis.json`.
pub fn file_of(folder: &str, title: &str) -> std::path::PathBuf {
    std::path::Path::new(folder).join(format!("{title}.{EXTENSION}"))
}

/// The analysis file's extension.
pub const EXTENSION: &str = "analysis.json";
/// Bumped when what's kept changes: an older file is analysed again.
pub const VERSION: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    version: u32,
    /// What the items, tempo and tracks were (`Mixdown::content_key`): any change, and it's stale.
    key: u64,
    analysed: Analysed,
}

/// The analysis kept at `path`, if it's of `key` (and this version).
pub fn load(path: &std::path::Path, key: u64) -> Option<Analysed> {
    let text = std::fs::read(path).ok()?;
    let kept: Kept = serde_json::from_slice(&text).ok()?;
    (kept.version == VERSION && kept.key == key).then_some(kept.analysed)
}

/// `analysed` kept at `path` for `key`, written whole (a temporary file renamed).
///
/// # Errors
///
/// The folder can't be written.
pub fn save(path: &std::path::Path, key: u64, analysed: &Analysed) -> std::io::Result<()> {
    let kept = Kept {
        version: VERSION,
        key,
        analysed: analysed.clone(),
    };
    let text = serde_json::to_vec(&kept).map_err(std::io::Error::other)?;
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

fn db(power: f64) -> f64 {
    if power > 1e-12 {
        (10.0 * power.log10()).max(QUIET_DB)
    } else {
        QUIET_DB
    }
}

fn r1(value: f64) -> f32 {
    ((value * 10.0).round() / 10.0) as f32
}

fn r2(value: f64) -> f32 {
    ((value * 100.0).round() / 100.0) as f32
}

/// The half-beat starts of `beats` (each beat's start, beat 0 at 0 s, and the song's end).
fn halves_of(beats: &[f64]) -> Vec<f64> {
    let mut halves = Vec::with_capacity(beats.len() * 2);
    for pair in beats.windows(2) {
        halves.push(pair[0]);
        halves.push((pair[0] + pair[1]) / 2.0);
    }
    halves.extend(beats.last());
    halves
}

/// Which half beat `t` seconds is in, if any.
fn half_at(halves: &[f64], t: f64) -> Option<usize> {
    let n = halves.partition_point(|start| *start <= t);
    (n > 0 && n < halves.len()).then(|| n - 1)
}

/// The beat (fractional) `t` seconds is.
fn beat_at(halves: &[f64], t: f64) -> f64 {
    match half_at(halves, t) {
        Some(h) => (h as f64 + (t - halves[h]) / (halves[h + 1] - halves[h]).max(1e-9)) / 2.0,
        None => (halves.len().saturating_sub(1)) as f64 / 2.0,
    }
}

/// Each track's hops gathered into half beats.
pub fn analyse(stems: &Stems) -> Analysed {
    let halves = halves_of(&stems.beats);
    let rate = f64::from(stems.rate.max(1));
    let count = halves.len().saturating_sub(1);
    let tracks = stems
        .tracks
        .iter()
        .map(|stem| {
            let (mut power, mut peak, mut bright, mut hops) = (vec![0.0; count], vec![0.0f64; count], vec![0.0; count], vec![0u32; count]);
            let mut levels: Vec<f64> = Vec::with_capacity(stem.samples.len() / HOP + 1);
            let mut hits = Vec::new();
            let mut last_hit = f64::NEG_INFINITY;
            let mut previous = 0.0f32;
            for (n, hop) in stem.samples.chunks(HOP).enumerate() {
                let (mut p, mut d) = (0.0f64, 0.0f64);
                for sample in hop {
                    p += f64::from(*sample) * f64::from(*sample);
                    let diff = f64::from(*sample - previous);
                    d += diff * diff;
                    previous = *sample;
                }
                p /= hop.len() as f64;
                d /= hop.len() as f64;
                let t = (n * HOP) as f64 / rate;
                let level = db(p);
                levels.push(level);
                if let Some(h) = half_at(&halves, t + hop.len() as f64 / rate / 2.0) {
                    power[h] += p;
                    hops[h] += 1;
                    peak[h] = peak[h].max(p);
                    if p > 1e-12 {
                        bright[h] += p * rate / core::f64::consts::PI * ((d / p).sqrt() / 2.0).min(1.0).asin();
                    }
                }
                // A hit is judged a hop late: it must be the most of its neighbours.
                if n >= 1 {
                    let at = n - 1;
                    let rise = |k: usize| levels[k] - levels[k.saturating_sub(3)..k].iter().copied().fold(BEFORE_DB, f64::max);
                    let here = rise(at);
                    let t_at = (at * HOP) as f64 / rate;
                    let most = here >= rise(n) && (at == 0 || here >= rise(at - 1));
                    if here >= HIT_RISE_DB && most && levels[at] > HIT_FLOOR_DB && t_at - last_hit >= HIT_GAP_S {
                        // Where in its hop it starts: the first sample a tenth as loud as the hop and the next at their loudest.
                        let near = &stem.samples[at * HOP..((at + 2) * HOP).min(stem.samples.len())];
                        let loudest = near.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                        let into = near.iter().position(|x| x.abs() >= loudest / 10.0).unwrap_or(0);
                        let t_at = t_at + into as f64 / rate;
                        last_hit = t_at;
                        let strength = (here / 30.0).min(1.0) * ((levels[at] - HIT_FLOOR_DB) / 40.0).clamp(0.1, 1.0);
                        hits.push((beat_at(&halves, t_at), strength as f32));
                    }
                }
            }
            for h in 0..count {
                if power[h] > 0.0 {
                    bright[h] /= power[h];
                }
                power[h] /= f64::from(hops[h].max(1));
            }
            Track {
                track: stem.track,
                name: stem.name.clone(),
                power,
                peak,
                bright,
                hits,
            }
        })
        .collect();
    Analysed { halves, tracks }
}

/// Half beats `from..to` (seconds) covers.
fn halves_in(an: &Analysed, from: f64, to: f64) -> core::ops::Range<usize> {
    let count = an.halves.len().saturating_sub(1);
    let first = an.halves.partition_point(|start| *start < from).min(count);
    let end = an.halves.partition_point(|start| *start < to).min(count);
    first..end.max(first)
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

fn section_of(an: &Analysed, region: &Region, wanted: &[&Track]) -> SectionAnalysis {
    let range = halves_in(an, region.start, region.end);
    let (from_beat, to_beat) = (range.start as f64 / 2.0, range.end as f64 / 2.0);
    let mut tracks: Vec<(f64, SectionTrack)> = wanted
        .iter()
        .filter_map(|track| {
            let power = mean(&track.power[range.clone()]);
            let peak = track.peak[range.clone()].iter().copied().fold(0.0, f64::max);
            let hits = track.hits.iter().filter(|(beat, _)| *beat >= from_beat && *beat < to_beat).count() as u32;
            (db(peak) > PLAYS_DB).then(|| {
                (
                    power,
                    SectionTrack {
                        name: track.name.clone(),
                        mean_db: r1(db(power)),
                        peak_db: r1(db(peak)),
                        hits,
                    },
                )
            })
        })
        .collect();
    tracks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let energy: f64 = tracks.iter().map(|(power, _)| power).sum();
    let hits: u32 = tracks.iter().map(|(_, track)| track.hits).sum();
    SectionAnalysis {
        region: region.id,
        name: region.name.clone(),
        start: region.start,
        end: region.end,
        from_beat: from_beat as f32,
        to_beat: to_beat as f32,
        energy_db: r1(db(energy)),
        hits_per_beat: r2(f64::from(hits) / (to_beat - from_beat).max(0.5)),
        tracks: tracks.into_iter().map(|(_, track)| track).collect(),
    }
}

fn summary(an: &Analysed, track: &Track) -> TrackSummary {
    let playing: Vec<f64> = track.power.iter().copied().filter(|p| db(*p) > PLAYS_DB).collect();
    TrackSummary {
        track: track.track,
        name: track.name.clone(),
        mean_db: r1(if playing.is_empty() { QUIET_DB } else { db(mean(&playing)) }),
        peak_db: r1(db(track.peak.iter().copied().fold(0.0, f64::max))),
        hits: track.hits.len() as u32,
        plays: r2(playing.len() as f64 / an.halves.len().saturating_sub(1).max(1) as f64),
    }
}

fn curves_of(track: &Track, range: core::ops::Range<usize>, per_beat: u8) -> TrackCurves {
    let step = if per_beat == 2 { 1 } else { 2 };
    let start = range.start - range.start % step;
    let (mut energy, mut bright) = (Vec::new(), Vec::new());
    let mut h = start;
    while h < range.end {
        let end = (h + step).min(track.power.len());
        let power = mean(&track.power[h..end]);
        let weighted: f64 = (h..end).map(|k| track.power[k] * track.bright[k]).sum::<f64>();
        let total: f64 = track.power[h..end].iter().sum();
        energy.push(db(power).round() as i16);
        bright.push(if db(power) > PLAYS_DB && total > 0.0 {
            ((weighted / total) / 10.0).round() as u32 * 10
        } else {
            0
        });
        h += step;
    }
    let (from, to) = (start as f64 / 2.0, range.end as f64 / 2.0);
    TrackCurves {
        track: track.track,
        name: track.name.clone(),
        from_beat: from as f32,
        energy_db: energy,
        brightness_hz: bright,
        hits: track
            .hits
            .iter()
            .filter(|(beat, _)| *beat >= from && *beat < to)
            .map(|(beat, strength)| [r2(*beat), r2(f64::from(*strength))])
            .collect(),
    }
}

/// What `request` asks of `an`, sections from `regions`.
pub fn answer(an: &Analysed, regions: &[Region], request: &AnalyzeSong) -> SongAnalysis {
    let wanted: Vec<&Track> = an
        .tracks
        .iter()
        .filter(|track| request.wants_track(track.track, &track.name))
        .collect();
    let regions: Vec<&Region> = regions.iter().filter(|region| request.wants_section(&region.name)).collect();
    let sections: Vec<SectionAnalysis> = regions.iter().map(|region| section_of(an, region, &wanted)).collect();
    let per_beat = request.per_beat();
    let count = an.halves.len().saturating_sub(1);
    let (mut curves, mut at_s) = (Vec::new(), Vec::new());
    if request.curves() {
        let range = match (request.section.is_some(), regions.first(), regions.last()) {
            (true, Some(first), Some(last)) => halves_in(an, first.start, last.end),
            (true, _, _) => 0..0,
            (false, _, _) => 0..count,
        };
        curves = wanted.iter().map(|track| curves_of(track, range.clone(), per_beat)).collect();
        let step = if per_beat == 2 { 1 } else { 2 };
        at_s = (range.start - range.start % step..range.end)
            .step_by(step)
            .map(|h| an.halves[h] as f32)
            .collect();
        at_s.iter_mut().for_each(|t| *t = ((*t * 1000.0).round()) / 1000.0);
    }
    SongAnalysis {
        beats: (count / 2) as u32,
        per_beat,
        tracks: wanted.iter().map(|track| summary(an, track)).collect(),
        sections,
        curves,
        at_s,
        note: "read from the items' files on the beat grid: before effects and faders, no mix rendered".into(),
        ms: 0,
        cached: false,
    }
}

/// `listen.measure_sections`: each region's level from every track, and
/// how much is sung from the tracks named as voices (none named: nothing
/// is judged vocal, and the note says so).
pub fn sections_measured(an: &Analysed, regions: &[Region]) -> SectionsMeasured {
    let all: Vec<&Track> = an.tracks.iter().collect();
    let sung: Vec<&Track> = an.tracks.iter().filter(|track| sung_name(&track.name)).collect();
    let levels: Vec<SectionLevel> = regions
        .iter()
        .map(|region| {
            let range = halves_in(an, region.start, region.end);
            let level = section_of(an, region, &all).energy_db;
            let sung_halves = range
                .clone()
                .filter(|h| db(sung.iter().map(|track| track.power[*h]).sum()) > SUNG_DB)
                .count();
            SectionLevel {
                region: region.id,
                name: region.name.clone(),
                start: region.start,
                end: region.end,
                level_db: f64::from(level),
                sung: if range.is_empty() {
                    0.0
                } else {
                    f64::from(r2(sung_halves as f64 / range.len() as f64))
                },
            }
        })
        .collect();
    let note = if sung.is_empty() {
        "no track is named as a voice (vocal, vox, voice, choir, bgv…): every track measured, nothing judged sung".into()
    } else {
        "level from every track; sung from the tracks named as voices, louder than -45 dBFS".into()
    };
    SectionsMeasured {
        measured: all.iter().map(|track| track.name.clone()).collect(),
        sung_from: sung.iter().map(|track| track.name.clone()).collect(),
        note,
        sections: section_contents(&levels).into_iter().collect::<Vec<SectionContent>>(),
    }
}

#[cfg(test)]
mod tests {
    use render::{Stem, Stems};

    use super::*;

    /// 120 bpm, 8 s: a kick (a decaying 60 Hz burst) on every beat, a
    /// hat (bright noise) on the offbeats of the second half only.
    fn fixture() -> Stems {
        let rate = RATE;
        let len = rate as usize * 8;
        let mut kick = vec![0.0f32; len];
        let mut hat = vec![0.0f32; len];
        let mut seed = 1u32;
        for beat in 0..16 {
            let at = beat * rate as usize / 2;
            for n in 0..2000 {
                let t = n as f32 / rate as f32;
                kick[at + n] = 0.8 * (-t * 30.0).exp() * (t * 60.0 * core::f32::consts::TAU).sin();
            }
            if beat >= 8 {
                let off = at + rate as usize / 4;
                for n in 0..4000 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                    hat[off + n] = 1.5 * noise * (-(n as f32) / 1500.0).exp();
                }
            }
        }
        Stems {
            rate,
            beats: (0..=16).map(|b| f64::from(b) * 0.5).collect(),
            tracks: vec![
                Stem {
                    track: TrackId(1),
                    name: "Kick".into(),
                    samples: kick,
                },
                Stem {
                    track: TrackId(2),
                    name: "Hat".into(),
                    samples: hat,
                },
            ],
        }
    }

    fn regions() -> Vec<Region> {
        vec![
            Region::new(marker::MarkId(1), 0.0, 4.0, "Verse"),
            Region::new(marker::MarkId(2), 4.0, 8.0, "Chorus"),
        ]
    }

    #[test]
    fn an_analysis_kept_is_read_back_only_for_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_of(&dir.path().display().to_string(), "Song");
        let an = analyse(&fixture());
        save(&path, 7, &an).unwrap();
        let back = load(&path, 7).expect("kept");
        assert_eq!(back.tracks[0].hits.len(), an.tracks[0].hits.len());
        assert!(load(&path, 8).is_none(), "another key is stale");
    }

    #[test]
    fn a_kick_on_every_beat_is_a_hit_on_every_beat() {
        let an = analyse(&fixture());
        let kick = &an.tracks[0];
        assert_eq!(kick.hits.len(), 16, "{:?}", kick.hits);
        for (n, (beat, strength)) in kick.hits.iter().enumerate() {
            assert!((beat - n as f64).abs() < 0.05, "hit {n} at beat {beat}");
            assert!(*strength > 0.3);
        }
        let hat = &an.tracks[1];
        assert_eq!(hat.hits.len(), 8);
        assert!(hat.hits.iter().all(|(beat, _)| *beat >= 8.4 && (beat.fract() - 0.5).abs() < 0.05));
    }

    #[test]
    fn a_hat_is_brighter_than_a_kick_and_the_chorus_is_busier() {
        let an = analyse(&fixture());
        let answer = answer(&an, &regions(), &AnalyzeSong::default());
        assert_eq!(answer.beats, 16);
        assert!(answer.curves.is_empty(), "no curves for the whole song unless asked");
        let (verse, chorus) = (&answer.sections[0], &answer.sections[1]);
        assert_eq!(verse.tracks.len(), 1, "only the kick plays in the verse");
        assert_eq!(chorus.tracks.len(), 2);
        assert!(chorus.hits_per_beat > verse.hits_per_beat);
        assert!((verse.hits_per_beat - 1.0).abs() < 0.01);
        let curves = answer_curves(&an);
        let kick = curves.iter().find(|c| c.name == "Kick").unwrap();
        let hat = curves.iter().find(|c| c.name == "Hat").unwrap();
        let bright = |c: &TrackCurves| c.brightness_hz.iter().copied().max().unwrap();
        assert!(
            bright(hat) > 3000 && bright(kick) < 400,
            "hat {} kick {}",
            bright(hat),
            bright(kick)
        );
        assert_eq!(kick.energy_db.len(), 8);
        assert!(kick.energy_db.iter().all(|db| *db > -30));
    }

    fn answer_curves(an: &Analysed) -> Vec<TrackCurves> {
        let asked = AnalyzeSong {
            section: Some("chorus".into()),
            ..AnalyzeSong::default()
        };
        let answer = answer(an, &regions(), &asked);
        assert_eq!(answer.sections.len(), 1);
        assert_eq!(answer.at_s.len(), 8);
        assert!((answer.at_s[0] - 4.0).abs() < 1e-6);
        answer.curves
    }

    #[test]
    fn a_track_filter_takes_a_name_or_an_id() {
        let an = analyse(&fixture());
        let by_name = answer(
            &an,
            &regions(),
            &AnalyzeSong {
                track: Some("hAt".into()),
                per_beat: Some(2),
                ..AnalyzeSong::default()
            },
        );
        assert_eq!(by_name.tracks.len(), 1);
        assert_eq!(by_name.curves[0].energy_db.len(), 32);
        let by_id = answer(
            &an,
            &regions(),
            &AnalyzeSong {
                track: Some("1".into()),
                ..AnalyzeSong::default()
            },
        );
        assert_eq!(by_id.tracks[0].name, "Kick");
    }

    #[test]
    fn sections_are_measured_from_every_track_with_no_voice_named() {
        let an = analyse(&fixture());
        let measured = sections_measured(&an, &regions());
        assert_eq!(measured.measured, ["Kick", "Hat"]);
        assert!(measured.sung_from.is_empty());
        assert!(measured.note.contains("every track"));
        assert!(!measured.sections[0].loud && measured.sections[1].loud);
        assert!(measured.sections.iter().all(|s| !s.vocal));
    }

    #[test]
    fn a_track_named_as_a_voice_is_what_sings() {
        let mut stems = fixture();
        stems.tracks[1].name = "Lead Vox".into();
        let measured = sections_measured(&analyse(&stems), &regions());
        assert_eq!(measured.sung_from, ["Lead Vox"]);
        assert!(!measured.sections[0].vocal && measured.sections[1].vocal);
    }
}
