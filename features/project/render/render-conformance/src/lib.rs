//! What every [`Listening`] promises: it refuses what the contract's rules
//! refuse before rendering anything, answers each point and track it's
//! asked about in the order asked, opens and closes live taps by
//! [`LiveTaps`]'s rule, and bounds and forgets its cache. Each
//! implementation runs them with `render_conformance::suite!(<make one>)`
//! in a test, where making one takes the song's tracks (a song of those
//! tracks, silent or not: no promise reads a figure).

use std::collections::BTreeSet;

use render::{
    AlignMics, Bands, Listen, ListenError, Listening, MeasureMix, Point, ReadTaps, Span, Tap, TrackPeaks, TrackSamples, cache_limit_bytes,
};
use track::TrackId;

/// The tracks every promise's song has.
fn tracks() -> Vec<TrackId> {
    (1..=10).map(TrackId).collect()
}

fn listen(points: Vec<Point>, span: Span) -> Listen {
    Listen {
        points,
        span,
        solo: BTreeSet::new(),
        fresh: false,
        exact: false,
        bands: Bands::Third,
    }
}

/// A refused request renders nothing and says why, by the contract's rules.
pub fn it_refuses_what_the_rules_refuse<L: Listening>(new: impl Fn(Vec<TrackId>) -> L) {
    let listening = new(tracks());
    let span = Span::new(1.0, 2.0);
    assert_eq!(listening.listen(listen(vec![], span)), Err(ListenError::NoPoints));
    assert_eq!(
        listening.listen(listen(vec![Point::post_fader(TrackId(1))], Span::new(2.0, 1.0))),
        Err(ListenError::EmptySpan { from: 2.0, to: 1.0 })
    );
    assert_eq!(
        listening.listen(listen(vec![Point::post_fader(TrackId(99))], span)),
        Err(ListenError::NoSuchTrack { track: TrackId(99) })
    );
    let nothing = MeasureMix {
        tracks: BTreeSet::new(),
        span,
        master: false,
        post_fader: true,
        bands: Bands::Octave,
        bypass_signal: false,
        exact: true,
        full: false,
    };
    assert_eq!(listening.measure_mix(nothing), Err(ListenError::NothingToMeasure));
    let align = AlignMics {
        sum: TrackId(1),
        mics: BTreeSet::new(),
        reference: None,
        hits: vec![],
        max_ms: 3.0,
        invert: true,
        allpass: true,
        exact: false,
    };
    assert_eq!(listening.align_mics(align), Err(ListenError::NoHits));
    let samples = TrackSamples {
        track: TrackId(1),
        span: Span::new(0.0, 60.0),
        rate: 8_000,
        channels: 1,
    };
    assert_eq!(
        listening.track_samples(samples),
        Err(ListenError::TooManySamples { values: 480_000 })
    );
}

/// A listen answers each point, in the order asked, with the bands asked
/// for; a measure answers each track asked and, when asked, the master.
pub fn it_answers_what_it_was_asked<L: Listening>(new: impl Fn(Vec<TrackId>) -> L) {
    let listening = new(tracks());
    let points = vec![
        Point {
            track: TrackId(2),
            at: Tap::PreFx,
        },
        Point::post_fader(TrackId(1)),
    ];
    let heard = listening
        .listen(listen(points.clone(), Span::new(0.0, 1.0)))
        .expect("a listen of tracks it has");
    let answered: Vec<Point> = heard.points.iter().map(|point| point.point.clone()).collect();
    assert_eq!(answered, points);
    assert_eq!(heard.bands_hz, Bands::Third.centres());
    assert!(
        heard
            .points
            .iter()
            .all(|point| point.figures.bands_db.len() == heard.bands_hz.len())
    );

    let measure = MeasureMix {
        tracks: [TrackId(3), TrackId(4)].into(),
        span: Span::new(0.0, 1.0),
        master: true,
        post_fader: true,
        bands: Bands::Octave,
        bypass_signal: false,
        exact: true,
        full: false,
    };
    let measured = listening.measure_mix(measure).expect("a measure of tracks it has");
    let rows: BTreeSet<Option<TrackId>> = measured.rows.iter().map(|row| row.track).collect();
    assert_eq!(rows, [None, Some(TrackId(3)), Some(TrackId(4))].into());

    let samples = TrackSamples {
        track: TrackId(1),
        span: Span::new(0.0, 0.5),
        rate: 8_000,
        channels: 2,
    };
    assert_eq!(listening.track_samples(samples).expect("a track it has").samples.len(), 8_000);
    let peaks = TrackPeaks {
        track: TrackId(1),
        span: Span::new(0.0, 2.0),
        points: Some(50),
        db: false,
    };
    let peaks = listening.track_peaks(peaks).expect("a track it has");
    assert_eq!((peaks.peaks.len(), peaks.step), (50, 2.0 / 50.0));
}

/// Live taps open once each, at most eight, never on a Signal block; a
/// read reads the open ones; closing says whether one was open.
pub fn it_opens_live_taps_by_the_rule<L: Listening>(new: impl Fn(Vec<TrackId>) -> L) {
    let listening = new(tracks());
    let kick = Point::post_fader(TrackId(1));
    let first = listening.open_live_tap(kick.clone(), Some(5.0)).expect("a tap on a track it has");
    assert_eq!(first.tap.keep_s, 5.0);
    let again = listening.open_live_tap(kick.clone(), Some(60.0)).expect("open already");
    assert_eq!(again.tap.keep_s, 5.0, "one already open stays as it is");
    let block = Point {
        track: TrackId(2),
        at: Tap::BlockPre { block: "tone.comp".into() },
    };
    assert_eq!(listening.open_live_tap(block, None), Err(ListenError::NotLive));
    for n in 2..=8 {
        listening.open_live_tap(Point::post_fader(TrackId(n)), None).expect("up to eight");
    }
    assert_eq!(
        listening.open_live_tap(Point::post_fader(TrackId(9)), None),
        Err(ListenError::TooManyTaps)
    );
    assert_eq!(
        listening
            .read_live_taps(ReadTaps {
                point: None,
                seconds: None
            })
            .len(),
        8
    );
    let one = listening.read_live_taps(ReadTaps {
        point: Some(kick.clone()),
        seconds: Some(30.0),
    });
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].seconds, 5.0, "at most what it keeps");
    assert!(listening.close_live_tap(kick.clone()));
    assert!(!listening.close_live_tap(kick));
    assert_eq!(
        listening
            .read_live_taps(ReadTaps {
                point: None,
                seconds: None
            })
            .len(),
        7
    );
}

/// The cache's bound is what was set (the default for none or 0), and
/// forgetting lets everything go.
pub fn it_bounds_and_forgets_its_cache<L: Listening>(new: impl Fn(Vec<TrackId>) -> L) {
    let listening = new(tracks());
    assert_eq!(listening.set_listen_cache_limit(Some(10)).limit_bytes, cache_limit_bytes(Some(10)));
    assert_eq!(listening.listen_cache().limit_bytes, cache_limit_bytes(Some(10)));
    assert_eq!(listening.set_listen_cache_limit(Some(0)).limit_bytes, cache_limit_bytes(None));
    listening
        .listen(listen(vec![Point::post_fader(TrackId(1))], Span::new(0.0, 1.0)))
        .expect("a listen of a track it has");
    let forgotten = listening.forget_listen_cache();
    assert_eq!((forgotten.recordings, forgotten.bytes, forgotten.warm_copies), (0, 0, 0));
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a [`Listening`] from a song's tracks.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The listening service's promises (`render-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_refuses_what_the_rules_refuse() {
                $crate::it_refuses_what_the_rules_refuse($new);
            }

            #[test]
            fn it_answers_what_it_was_asked() {
                $crate::it_answers_what_it_was_asked($new);
            }

            #[test]
            fn it_opens_live_taps_by_the_rule() {
                $crate::it_opens_live_taps_by_the_rule($new);
            }

            #[test]
            fn it_bounds_and_forgets_its_cache() {
                $crate::it_bounds_and_forgets_its_cache($new);
            }
        }
    };
}
