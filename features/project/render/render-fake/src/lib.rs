//! A [`Listening`] for tests: a song of the tracks it's made with, heard
//! as silence. It keeps the contract's rules (each request checked by
//! [`ListenAction::check`], a track it doesn't have refused, live taps by
//! [`LiveTaps`], the cache's bound by [`cache_limit_bytes`]), and each
//! listen counts one recording in its cache. It keeps the same promises as
//! a real engine (`render-conformance`).

use std::sync::{Mutex, MutexGuard, PoisonError};

use render::{
    AlignMics, Alignment, Bands, Figures, Gains, Heard, HitsHeard, HowRendered, Listen, ListenAction, ListenCache, ListenError, ListenHits,
    Listening, LiveTaps, MeasureMix, Measured, Peaks, Point, PointFile, PointHeard, ReadTaps, RenderMix, RenderPoints, RenderedFile,
    Samples, SectionContent, Span, TapReading, TapState, TrackMeasured, TrackPeaks, TrackSamples, cache_limit_bytes,
};
use track::TrackId;

#[derive(Default)]
struct Inner {
    taps: LiveTaps,
    cache: ListenCache,
}

/// The fake. Locks only its own state; nothing waits.
pub struct FakeListening {
    tracks: Vec<TrackId>,
    inner: Mutex<Inner>,
}

impl FakeListening {
    /// A song of `tracks`, silent, its cache empty at the default bound.
    pub fn new(tracks: Vec<TrackId>) -> FakeListening {
        FakeListening {
            tracks,
            inner: Mutex::new(Inner {
                taps: LiveTaps::default(),
                cache: ListenCache {
                    limit_bytes: cache_limit_bytes(None),
                    ..ListenCache::default()
                },
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn has(&self, track: TrackId) -> Result<(), ListenError> {
        if self.tracks.contains(&track) {
            Ok(())
        } else {
            Err(ListenError::NoSuchTrack { track })
        }
    }

    fn check(&self, action: ListenAction, tracks: impl IntoIterator<Item = TrackId>) -> Result<(), ListenError> {
        action.check()?;
        tracks.into_iter().try_for_each(|track| self.has(track))
    }

    fn heard(&self, point: Point, bands: Bands) -> PointHeard {
        PointHeard {
            point,
            figures: Figures::silent(bands),
            dynamics: Vec::new(),
            latency: 0,
        }
    }

    fn tap_state(tap: &render::LiveTap) -> TapState {
        TapState {
            tap: tap.clone(),
            heard_s: 0.0,
            receiving: false,
            dropped_blocks: 0,
        }
    }
}

fn points_tracks(points: &[Point]) -> Vec<TrackId> {
    points.iter().map(|point| point.track).collect()
}

impl Listening for FakeListening {
    fn listen(&self, request: Listen) -> Result<Heard, ListenError> {
        self.check(ListenAction::Listen(request.clone()), points_tracks(&request.points))?;
        self.lock().cache.recordings += 1;
        Ok(Heard {
            span: request.span,
            bands_hz: request.bands.centres(),
            points: request.points.into_iter().map(|point| self.heard(point, request.bands)).collect(),
            rendered: HowRendered::default(),
        })
    }

    fn listen_hits(&self, request: ListenHits) -> Result<HitsHeard, ListenError> {
        self.check(ListenAction::ListenHits(request.clone()), [request.sum])?;
        Err(ListenError::Failed {
            why: "the fake has no hits to hear".into(),
        })
    }

    fn align_mics(&self, request: AlignMics) -> Result<Alignment, ListenError> {
        self.check(ListenAction::AlignMics(request.clone()), [request.sum])?;
        Ok(Alignment {
            mics: Vec::new(),
            predicted: Gains::default(),
            rendered: HowRendered::default(),
        })
    }

    fn measure_mix(&self, request: MeasureMix) -> Result<Measured, ListenError> {
        self.check(ListenAction::MeasureMix(request.clone()), request.tracks.iter().copied())?;
        let row = |track| TrackMeasured {
            track,
            figures: Figures::silent(request.bands),
            share_db: None,
            raw: request.bypass_signal.then(|| Figures::silent(request.bands)),
            latency: 0,
        };
        let master = request.master.then(|| row(None));
        Ok(Measured {
            span: request.span,
            post_fader: request.post_fader,
            bands_hz: request.bands.centres(),
            rows: master
                .into_iter()
                .chain(request.tracks.iter().map(|track| row(Some(*track))))
                .collect(),
            latency: 0,
            rendered: HowRendered::default(),
        })
    }

    fn trace_sound(&self, request: render::TraceSound) -> Result<render::SoundTraced, ListenError> {
        request.check()?;
        Ok(render::SoundTraced::of(request.at, render::Bands::Third.centres(), Vec::new()))
    }

    fn measure_sections(&self) -> Result<render::SectionsMeasured, ListenError> {
        Ok(render::SectionsMeasured {
            measured: Vec::new(),
            sung_from: Vec::new(),
            note: "the fake measures nothing".into(),
            sections: Vec::<SectionContent>::new(),
        })
    }

    fn analyze_song(&self, request: render::AnalyzeSong) -> Result<render::SongAnalysis, ListenError> {
        request.check()?;
        Err(ListenError::Failed {
            why: "the fake reads no files".into(),
        })
    }

    fn compare_sounds(&self, request: render::CompareSounds) -> Result<render::SoundsCompared, ListenError> {
        self.check(ListenAction::CompareSounds(request), [])?;
        Err(ListenError::Failed {
            why: "the fake reads no files".into(),
        })
    }

    fn render_points(&self, request: RenderPoints) -> Result<Vec<PointFile>, ListenError> {
        self.check(ListenAction::RenderPoints(request.clone()), points_tracks(&request.points))?;
        Err(ListenError::Failed {
            why: "the fake writes no files".into(),
        })
    }

    fn render_mix(&self, request: RenderMix) -> Result<Vec<RenderedFile>, ListenError> {
        self.check(ListenAction::RenderMix(request), [])?;
        Err(ListenError::Failed {
            why: "the fake writes no files".into(),
        })
    }

    fn start_render(&self, request: RenderMix) -> Result<render::RenderReport, ListenError> {
        self.check(ListenAction::StartRender(request), [])?;
        Err(ListenError::Failed {
            why: "the fake writes no files".into(),
        })
    }

    fn read_render(&self, id: Option<render::RenderId>, _series: bool, _file: Option<usize>) -> Result<render::RenderReport, ListenError> {
        Err(ListenError::NoSuchRender { id: id.unwrap_or(0) })
    }

    fn cancel_render(&self, _id: render::RenderId) -> bool {
        false
    }

    fn list_renders(&self) -> Vec<render::RenderReport> {
        Vec::new()
    }

    fn open_render(&self, path: String) -> Result<render::RenderReport, ListenError> {
        Err(ListenError::Failed {
            why: format!("the fake keeps no renders: {path}"),
        })
    }

    fn export_render_page(&self, id: Option<render::RenderId>, _path: Option<String>) -> Result<String, ListenError> {
        Err(ListenError::NoSuchRender { id: id.unwrap_or(0) })
    }

    fn open_live_tap(&self, point: Point, keep_s: Option<f64>) -> Result<TapState, ListenError> {
        self.has(point.track)?;
        let mut inner = self.lock();
        inner.taps = inner.taps.open(point.clone(), keep_s)?;
        Ok(Self::tap_state(inner.taps.tap(&point).expect("just opened")))
    }

    fn close_live_tap(&self, point: Point) -> bool {
        let mut inner = self.lock();
        let open = inner.taps.tap(&point).is_some();
        inner.taps = inner.taps.close(&point);
        open
    }

    fn read_live_taps(&self, request: ReadTaps) -> Vec<TapReading> {
        let inner = self.lock();
        inner
            .taps
            .taps()
            .iter()
            .filter(|tap| request.point.as_ref().is_none_or(|point| *point == tap.point))
            .map(|tap| TapReading {
                state: Self::tap_state(tap),
                seconds: request.seconds_of(tap),
                figures: None,
            })
            .collect()
    }

    fn listen_cache(&self) -> ListenCache {
        self.lock().cache
    }

    fn set_listen_cache_limit(&self, limit_mb: Option<u64>) -> ListenCache {
        let mut inner = self.lock();
        inner.cache.limit_bytes = cache_limit_bytes(limit_mb);
        inner.cache
    }

    fn forget_listen_cache(&self) -> ListenCache {
        let mut inner = self.lock();
        inner.cache = ListenCache {
            limit_bytes: inner.cache.limit_bytes,
            evicted: inner.cache.evicted,
            ..ListenCache::default()
        };
        inner.cache
    }

    fn track_samples(&self, request: TrackSamples) -> Result<Samples, ListenError> {
        self.check(ListenAction::ReadTrackSamples(request.clone()), [request.track])?;
        Ok(Samples {
            from: request.span.from,
            rate: request.rate,
            channels: request.channels,
            samples: vec![0.0; request.values() as usize],
        })
    }

    fn track_peaks(&self, request: TrackPeaks) -> Result<Peaks, ListenError> {
        self.check(ListenAction::ReadTrackPeaks(request.clone()), [request.track])?;
        let Span { from, to } = request.span;
        let count = request.count();
        Ok(Peaks {
            from,
            step: (to - from) / f64::from(count),
            peaks: vec![0.0; count as usize],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    render_conformance::suite!(FakeListening::new);

    #[test]
    fn a_listen_counts_a_recording_and_forgetting_keeps_the_bound() {
        let fake = FakeListening::new(vec![TrackId(1)]);
        fake.set_listen_cache_limit(Some(5));
        let listen = Listen {
            points: vec![Point::post_fader(TrackId(1))],
            span: Span::new(0.0, 1.0),
            solo: Default::default(),
            fresh: false,
            exact: false,
            bands: Bands::Octave,
        };
        fake.listen(listen).unwrap();
        assert_eq!(fake.listen_cache().recordings, 1);
        assert_eq!(fake.forget_listen_cache().limit_bytes, cache_limit_bytes(Some(5)));
    }
}
