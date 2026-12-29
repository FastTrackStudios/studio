//! Gain staging hears the exact mixer tap. A peak or an average from
//! individual clips cannot account for overlaps, sends, rides and effects.
//! Keep the gated measurement, never a song's worth of rendered samples.
use std::sync::{Arc, Mutex};

use render::{Hears, Listen, ListenError, Loudness, Mixdown, Point, Span, Tap};
use track::TrackId;

use crate::{JobsRef, Work, measure::Meter};

/// Measurements for the currently open mix. The caller provides the
/// recording fingerprint from the same worker that measures clips.
pub struct Levels {
    direct: Option<Direct>,
    snapshot: Option<Snapshot>,
    fingerprint: Fingerprint,
    mix: Arc<dyn Mixdown>,
    jobs: JobsRef,
    ready: Mutex<Option<Ready>>,
}

type Block<'a> = dyn FnMut(&[f32]) -> bool + 'a;
pub type Direct = Arc<dyn Fn(TrackId, bool, f64, &mut Block<'_>) -> Option<()> + Send + Sync>;

pub type Snapshot = Arc<dyn Fn() -> Option<render::SongNow> + Send + Sync>;
pub type Fingerprint = Arc<dyn Fn(&[String], &dyn Fn() -> bool) -> Option<[u8; 32]> + Send + Sync>;

struct Ready {
    key: [u8; 32],
    points: std::collections::BTreeMap<Point, Loudness>,
}

impl Levels {
    #[must_use]
    pub fn new(mix: Arc<dyn Mixdown>, jobs: JobsRef, fingerprint: Fingerprint) -> Self {
        Self {
            mix,
            direct: None,
            snapshot: None,
            jobs,
            fingerprint,
            ready: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn with_song(mut self, snapshot: Snapshot) -> Self {
        self.snapshot = Some(snapshot);
        self
    }

    fn song(&self) -> Option<render::SongNow> {
        match &self.snapshot {
            Some(current) => current(),
            None => Some(self.mix.song()),
        }
    }

    #[must_use]
    pub fn with_direct(mut self, direct: Direct) -> Self {
        self.direct = Some(direct);
        self
    }

    pub fn clear(&self) {
        self.ready.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    }

    fn measure(&self, point: &Point, span: Span, mut advance: impl FnMut(u64) -> Result<(), ListenError>) -> Result<Loudness, ListenError> {
        let rate = self.mix.rate();
        let mut left = (span.seconds() * f64::from(rate) + 0.5) as u64;
        let upto = span.from + left as f64 / f64::from(rate);
        let hears = Hears::Point { point: point.clone() };
        let mut mixing = self.mix.start(&hears, span.from, upto).map_err(|why| ListenError::Failed { why })?;
        let mut meter = Meter::new(rate);
        let mut block = Vec::new();
        while left > 0 {
            let now = left.min(crate::files::BLOCK);
            block.clear();
            mixing.render(now, &mut block).map_err(|why| ListenError::Failed { why })?;
            meter.push(&block);
            advance(now)?;
            left -= now;
        }
        Ok(meter.finish().0)
    }

    /// Reuse only values prepared for these exact recordings and this
    /// mixer state. The project key alone cannot detect a replaced WAV.
    /// Album songs have their own media roots, independent of the open mix.
    pub fn album_key(&self, song: &render::SongNow) -> Option<[u8; 32]> {
        let mut rooted = song.clone();
        rooted.media = song
            .media
            .iter()
            .map(|path| crate::files::on_disk(&song.folder, path).to_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        self.key(&rooted, &|| true)
    }

    fn key(&self, song: &render::SongNow, resume: &dyn Fn() -> bool) -> Option<[u8; 32]> {
        let recordings = (self.fingerprint)(&song.media, resume)?;
        let mut hash = blake3::Hasher::new();
        hash.update(b"session-gain-staging-3");
        hash.update(&recordings);
        hash.update(&self.mix.rate().to_le_bytes());
        hash.update(&song.key.to_le_bytes());
        hash.update(song.folder.as_bytes());
        Some(*hash.finalize().as_bytes())
    }

    pub fn prepare(&self, tracks: &[TrackId], resume: &dyn Fn() -> bool) {
        if tracks.is_empty() || !resume() {
            return;
        }
        let Some(song) = self.song() else { return };
        let span = Span {
            from: 0.,
            to: render::song_end(song.items_end, &song.marks),
        };
        if span.to <= 0. {
            return;
        }
        let Some(key) = self.key(&song, resume) else { return };
        for at in [Tap::PreFx, Tap::PostFader] {
            for &track in tracks {
                if !resume() {
                    return;
                }
                let point = Point { track, at: at.clone() };
                if self.kept(&key, &point).is_some() {
                    continue;
                }
                let path = Self::cache_path(&song.folder, key, &point);
                if let Some(level) = path.as_deref().and_then(|path| Self::read(path, &key, &point)) {
                    self.put(key, point, level);
                    continue;
                }
                let Some(direct) = &self.direct else { return };
                let mut meter = Meter::new(self.mix.rate());
                if direct(track, at == Tap::PostFader, span.to, &mut |block| {
                    if !resume() {
                        return false;
                    }
                    meter.push(block);
                    true
                })
                .is_none()
                {
                    continue;
                }
                let level = meter.finish().0;
                if !resume() || self.song().and_then(|now| self.key(&now, &|| false)) != Some(key) {
                    return;
                }
                if let Some(path) = path {
                    let _ = Self::save(&path, &key, &point, level);
                }
                self.put(key, point, level);
            }
        }
    }

    fn cache_path(folder: &str, key: [u8; 32], point: &Point) -> Option<std::path::PathBuf> {
        let folder = std::path::Path::new(folder);
        let track = point.track.0;
        let tap = match point.at {
            Tap::PreFx => "trim",
            Tap::PostFader => "fader",
            _ => return None,
        };
        folder.is_absolute().then(|| {
            folder
                .join("Peaks")
                .join(format!("{}-{track}-{tap}.levels", blake3::Hash::from(key).to_hex()))
        })
    }

    fn read(path: &std::path::Path, key: &[u8; 32], point: &Point) -> Option<Loudness> {
        use std::io::Read as _;
        let mut bytes = [0; 72];
        std::fs::File::open(path).ok()?.read_exact(&mut bytes).ok()?;
        if Self::checksum(key, point, &bytes[32..]).as_bytes() != &bytes[..32] {
            return None;
        }
        let mut numbers = [0.; 5];
        for (value, raw) in numbers.iter_mut().zip(bytes[32..].as_chunks::<8>().0) {
            *value = f64::from_le_bytes(*raw);
        }
        let [integrated_lufs, short_term_max_lufs, range_lu, true_peak_dbtp, peak_dbfs] = numbers;
        Some(Loudness {
            integrated_lufs,
            short_term_max_lufs,
            range_lu,
            true_peak_dbtp,
            peak_dbfs,
        })
    }

    fn checksum(key: &[u8; 32], point: &Point, bytes: &[u8]) -> blake3::Hash {
        let mut hash = blake3::Hasher::new_keyed(key);
        hash.update(&point.track.0.to_le_bytes());
        hash.update(&[u8::from(point.at == Tap::PostFader)]);
        hash.update(bytes);
        hash.finalize()
    }

    fn save(path: &std::path::Path, key: &[u8; 32], point: &Point, level: Loudness) -> Option<()> {
        use std::io::Write as _;
        let values = [
            level.integrated_lufs,
            level.short_term_max_lufs,
            level.range_lu,
            level.true_peak_dbtp,
            level.peak_dbfs,
        ];
        let bytes = values.map(f64::to_le_bytes);
        let bytes = bytes.as_flattened();
        // Never the song's folder again: its drive may be gone, and one made
        // where it was passes for the song. Without `Peaks` the file fails.
        let _ = std::fs::create_dir(path.parent()?);
        let tmp = path.with_extension(format!("{}.partial", std::process::id()));
        let mut file = std::fs::File::create_new(&tmp).ok()?;
        let wrote = file
            .write_all(Self::checksum(key, point, bytes).as_bytes())
            .and_then(|()| file.write_all(bytes));
        drop(file);
        if wrote.and_then(|()| std::fs::rename(&tmp, path)).is_err() {
            let _ = std::fs::remove_file(tmp);
            return None;
        }
        Some(())
    }

    fn kept(&self, key: &[u8; 32], point: &Point) -> Option<Loudness> {
        let ready = self.ready.lock().ok()?;
        ready.as_ref().filter(|r| &r.key == key)?.points.get(point).copied()
    }

    fn put(&self, key: [u8; 32], point: Point, level: Loudness) {
        let mut ready = self.ready.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if ready.as_ref().is_none_or(|r| r.key != key) {
            *ready = Some(Ready {
                key,
                points: Default::default(),
            });
        }
        if let Some(r) = &mut *ready {
            r.points.insert(point, level);
        }
    }

    /// Read the control points in request order. Only missing taps render.
    ///
    /// # Errors
    /// Invalid points, a failed render or cancellation.
    pub fn get(&self, request: &Listen) -> Result<Vec<Loudness>, ListenError> {
        request.check()?;
        let ready = self.song();
        let can_reuse = ready.is_some();
        let song = ready.unwrap_or_else(|| self.mix.song());
        let full =
            can_reuse && !request.fresh && request.span.from == 0. && request.span.to == render::song_end(song.items_end, &song.marks);
        let key = if full { self.key(&song, &|| false) } else { None };
        let mut job = None;
        let mut levels = Vec::with_capacity(request.points.len());
        for point in &request.points {
            if song.tracks.get(point.track).is_none() {
                return Err(ListenError::NoSuchTrack { track: point.track });
            }
            let level = key.and_then(|key| self.kept(&key, point));
            if let Some(level) = level {
                levels.push(level);
                continue;
            }
            let work = job.get_or_insert_with(|| {
                let mut work = Work::start(Some(&self.jobs), "Measuring loudness".into());
                work.total((request.span.seconds() * f64::from(self.mix.rate()) + 0.5) as u64 * request.points.len() as u64);
                work
            });
            // Hear only the requested strip first, with the same eligibility
            // checks as background preparation. Unsupported routes still
            // render the exact mixer tap. A cancellation must never retry.
            if full
                && matches!(point.at, Tap::PreFx | Tap::PostFader)
                && let Some(direct) = &self.direct
            {
                let before = work.done;
                let mut meter = Meter::new(self.mix.rate());
                let complete = direct(point.track, point.at == Tap::PostFader, request.span.to, &mut |block| {
                    if work.advance((block.len() / 2) as u64).is_err() {
                        return false;
                    }
                    meter.push(block);
                    true
                });
                work.advance(0)?;
                if complete.is_some() {
                    levels.push(meter.finish().0);
                    continue;
                }
                work.done = before;
            }
            levels.push(self.measure(point, request.span, |frames| work.advance(frames))?);
        }
        if let Some(mut work) = job {
            work.advance(0)?;
        }
        Ok(levels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::support::{RATE, Tones, tone};
    use track::Track;

    #[test]
    fn cancelling_a_requested_strip_stops_before_full_mix_fallback() {
        use jobs::Jobs as _;
        let track = TrackId(1);
        let mix = Tones::new(
            vec![(Track::new(track, "Audio"), tone(337., 0.16, 0.15, 4.1, 4.27))],
            Default::default(),
            ".",
        );
        let jobs = Arc::new(jobs_fake::BoardJobs::new());
        let board = jobs.clone();
        let levels = Levels::new(mix.clone(), jobs.clone(), Arc::new(|_, _| None)).with_direct(Arc::new(move |id, _, _, feed| {
            assert_eq!(id, track);
            let job = &board.list()[0];
            assert_eq!(job.label, "Measuring loudness");
            assert!(feed(&[0.; 512]));
            assert_eq!(board.list()[0].done, 256);
            board.cancel(job.id).unwrap();
            assert!(!feed(&[0.; 512]));
            None
        }));
        let request = Listen {
            points: vec![Point { track, at: Tap::PreFx }],
            span: Span::new(0., mix.song().items_end),
            solo: Default::default(),
            fresh: false,
            exact: false,
            bands: Default::default(),
        };
        assert!(matches!(levels.get(&request), Err(ListenError::Cancelled)));
        assert!(jobs.list().is_empty());
    }

    #[test]
    fn a_level_is_kept_in_a_song_thats_there_and_never_makes_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let song = root.path().join("Songs/River");
        let point = Point {
            track: TrackId(1),
            at: Tap::PreFx,
        };
        let level = crate::measure::figures(&tone(337., 0.16, 0.15, 4.1, 4.27), RATE, Default::default()).loudness;
        let path = song.join("Peaks/a.levels");
        assert!(Levels::save(&path, &[1; 32], &point, level).is_none());
        assert!(!root.path().join("Songs").exists(), "its drive has gone");
        std::fs::create_dir_all(&song).unwrap();
        Levels::save(&path, &[1; 32], &point, level).unwrap();
        assert_eq!(Levels::read(&path, &[1; 32], &point), Some(level));
    }

    #[test]
    fn prepared_taps_match_the_original_render_and_follow_the_mix_and_recording() {
        let samples = tone(337., 0.16, 0.15, 4.1, 4.27);
        let expected = crate::measure::figures(&samples, RATE, Default::default()).loudness;
        let track = TrackId(1);
        let mix = Tones::new(vec![(Track::new(track, "Audio"), samples)], Default::default(), ".");
        let sources = Arc::new(std::sync::atomic::AtomicU8::new(1));
        let file = sources.clone();
        let levels = Levels::new(
            mix.clone(),
            Arc::new(jobs_fake::BoardJobs::new()),
            Arc::new(move |_, _| Some([file.load(std::sync::atomic::Ordering::Relaxed); 32])),
        )
        .with_direct(Arc::new(|_, _, _, feed| {
            let samples = tone(337., 0.16, 0.15, 4.1, 4.27);
            samples.chunks(512).all(feed).then_some(())
        }));
        let point = Point { track, at: Tap::PreFx };
        let song = mix.song();
        let request = Listen {
            points: vec![point.clone()],
            span: Span::new(0., song.items_end),
            solo: Default::default(),
            fresh: false,
            exact: false,
            bands: Default::default(),
        };
        let key = || levels.key(&mix.song(), &|| false).unwrap();
        assert_eq!(levels.get(&request).unwrap(), vec![expected]);
        levels.prepare(&[track], &|| false);
        assert!(levels.kept(&key(), &point).is_none());
        levels.prepare(&[track], &|| true);
        assert_eq!(levels.kept(&key(), &point), Some(expected));
        assert_eq!(levels.get(&request).unwrap(), vec![expected]);
        sources.store(2, std::sync::atomic::Ordering::Relaxed);
        assert!(levels.kept(&key(), &point).is_none());
        sources.store(1, std::sync::atomic::Ordering::Relaxed);
        mix.edit();
        assert!(levels.kept(&key(), &point).is_none());
    }
}
