extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::*;

fn kick() -> TrackId {
    TrackId(1)
}

fn snare() -> TrackId {
    TrackId(2)
}

fn span() -> Span {
    Span::new(10.0, 14.0)
}

fn listen(points: Vec<Point>) -> Listen {
    Listen {
        points,
        span: span(),
        solo: BTreeSet::new(),
        fresh: false,
        exact: false,
        bands: Bands::Third,
    }
}

fn fix(delay_samples: i32, invert: bool, score: f64) -> Fix {
    Fix {
        delay_samples,
        invert,
        allpass: Vec::new(),
        gains: Gains { score, ..Gains::default() },
    }
}

fn row(track: Option<TrackId>, lufs: f64) -> TrackMeasured {
    let mut figures = Figures::silent(Bands::Octave);
    figures.loudness.integrated_lufs = lufs;
    TrackMeasured {
        track,
        figures,
        share_db: None,
        raw: None,
        latency: 0,
    }
}

#[test]
fn a_point_is_post_fader_unless_told_and_reads_as_words() {
    let point: Point = serde_json::from_str(r#"{"track": 1}"#).unwrap();
    assert_eq!(point, Point::post_fader(kick()));
    let point: Point = serde_json::from_str(r#"{"track": 1, "at": {"fx_out": {"place": 2}}}"#).unwrap();
    assert_eq!(point.at, Tap::FxOut { place: 2 });
    assert_eq!(
        serde_json::to_string(&Point {
            track: kick(),
            at: Tap::PreFx
        })
        .unwrap(),
        r#"{"track":1,"at":"pre_fx"}"#
    );
}

#[test]
fn bands_are_the_old_engines_centres() {
    let octaves = Bands::Octave.centres();
    assert_eq!((octaves.len(), octaves[0], octaves[9]), (10, 31.25, 16_000.0));
    let thirds = Bands::Third.centres();
    assert_eq!((thirds.len(), thirds[17]), (31, 1000.0));
    assert!((thirds[0] - 1000.0 / 2f64.powf(17.0 / 3.0)).abs() < 1e-9);
    assert!((thirds[30] - 1000.0 * 2f64.powf(13.0 / 3.0)).abs() < 1e-6);
    assert!(thirds.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn listen_is_checked_before_it_renders() {
    let good = ListenAction::Listen(listen(vec![Point::post_fader(kick())]));
    assert_eq!(good.check(), Ok(()));
    assert_eq!(ListenAction::Listen(listen(vec![])).check(), Err(ListenError::NoPoints));
    let mut backwards = listen(vec![Point::post_fader(kick())]);
    backwards.span = Span::new(5.0, 5.0);
    assert_eq!(
        ListenAction::Listen(backwards).check(),
        Err(ListenError::EmptySpan { from: 5.0, to: 5.0 })
    );
    let zero = Point {
        track: kick(),
        at: Tap::FxIn { place: 0 },
    };
    assert_eq!(ListenAction::Listen(listen(vec![zero])).check(), Err(ListenError::NoPlaceZero));
    let unnamed = Point {
        track: kick(),
        at: Tap::BlockPost { block: String::new() },
    };
    assert_eq!(ListenAction::Listen(listen(vec![unnamed])).check(), Err(ListenError::NoBlock));
}

#[test]
fn a_difference_is_after_minus_before_band_by_band() {
    let mut before = Figures::silent(Bands::Octave);
    before.loudness.integrated_lufs = -20.0;
    before.bands_db = vec![-30.0; 10];
    let mut after = before.clone();
    after.loudness.integrated_lufs = -18.5;
    after.bands_db[3] = -27.0;
    let difference = after.minus(&before);
    assert_eq!(difference.loudness.integrated_lufs, 1.5);
    assert_eq!((difference.bands_db[3], difference.bands_db[4]), (3.0, 0.0));
    assert_eq!(
        Figures::silent(Bands::Third)
            .minus(&Figures::silent(Bands::Third))
            .loudness
            .peak_dbfs,
        0.0
    );
}

#[test]
fn hits_need_times_or_a_name_and_a_window_up_to_eight_seconds() {
    let mut hits = ListenHits {
        sum: kick(),
        mics: BTreeSet::new(),
        reference: None,
        hits: vec![1.0, 2.0],
        of: None,
        others: Vec::new(),
        change: Vec::new(),
        at: Tap::default(),
        window_pre_ms: HIT_PRE_MS,
        window_ms: None,
        exact: false,
    };
    assert_eq!(hits.check(), Ok(()));
    hits.window_ms = Some(MAX_HIT_WINDOW_MS + 1.0);
    assert_eq!(hits.check(), Err(ListenError::BadWindow));
    hits.window_ms = Some(MAX_HIT_WINDOW_MS);
    hits.of = Some(HitsOf::default());
    assert_eq!(hits.check(), Err(ListenError::HitsTwice));
    hits.of = None;
    hits.hits.push(f64::NAN);
    assert!(matches!(hits.check(), Err(ListenError::NotATime { .. })));
    hits.hits.clear();
    assert_eq!(hits.check(), Err(ListenError::NoHits));
    hits.of = Some(HitsOf::default());
    assert_eq!(hits.check(), Ok(()), "named, they're found in the song");
}

#[test]
fn an_alignment_takes_the_old_defaults_and_refuses_no_room() {
    let align: AlignMics = serde_json::from_str(r#"{"sum": 1, "hits": [1.0]}"#).unwrap();
    assert_eq!((align.max_ms, align.invert, align.allpass), (ALIGN_MAX_MS, true, true));
    assert_eq!(align.check(), Ok(()));
    let none = AlignMics { max_ms: 0.0, ..align };
    assert_eq!(none.check(), Err(ListenError::BadWindow));
}

#[test]
fn the_chosen_fix_is_the_best_unless_a_smaller_move_is_within_a_tenth() {
    assert_eq!(choose_fix(&[fix(12, false, 0.15)]), None, "0.2 dB or less isn't worth it");
    let candidates = [fix(12, false, 1.0), fix(-3, false, 0.95), fix(0, true, 0.5)];
    assert_eq!(choose_fix(&candidates), Some(&candidates[1]));
    let candidates = [fix(12, false, 1.0), fix(-3, false, 0.8)];
    assert_eq!(choose_fix(&candidates), Some(&candidates[0]));
    assert_eq!(choose_fix(&[]), None);
}

#[test]
fn a_fix_holds_two_second_order_sections_and_one_first_order_in_range() {
    let second = AllPass { hz: 120.0, q: Some(0.7) };
    let first = AllPass { hz: 200.0, q: None };
    let mut candidate = fix(0, false, 1.0);
    candidate.allpass = vec![second, second, first];
    assert_eq!(candidate.check(), Ok(()));
    candidate.allpass.push(second);
    assert_eq!(candidate.check(), Err(ListenError::TooManyAllPass));
    candidate.allpass = vec![first, first];
    assert_eq!(candidate.check(), Err(ListenError::TooManyAllPass));
    let low = AllPass { hz: 20.0, q: Some(1.0) };
    candidate.allpass = vec![low];
    assert_eq!(candidate.check(), Err(ListenError::BadAllPass { section: low }));
    assert!(AllPass { hz: 100.0, q: Some(3.0) }.check().is_err());
}

#[test]
fn measuring_needs_tracks_or_the_master() {
    let measure: MeasureMix = serde_json::from_value(serde_json::json!({"span": {"from": 0.0, "to": 30.0}})).unwrap();
    assert!(measure.master && measure.post_fader && measure.exact && !measure.full);
    assert_eq!(measure.check(), Ok(()));
    let nothing = MeasureMix {
        master: false,
        ..measure.clone()
    };
    assert_eq!(nothing.check(), Err(ListenError::NothingToMeasure));
    let mut kick_only = nothing;
    kick_only.tracks.insert(kick());
    assert_eq!(ListenAction::MeasureMix(kick_only).check(), Ok(()));
}

#[test]
fn signal_gain_is_processed_minus_raw() {
    let mut measured = row(Some(kick()), -18.0);
    assert_eq!(measured.signal_gain_db(), None);
    measured.raw = Some(row(None, -20.5).figures);
    assert_eq!(measured.signal_gain_db(), Some(2.5));
}

#[test]
fn the_balance_is_loudest_first_against_the_reference_without_the_master() {
    let measured = Measured {
        span: span(),
        post_fader: true,
        bands_hz: Bands::Octave.centres(),
        rows: vec![row(None, -10.0), row(Some(kick()), -20.0), row(Some(snare()), -17.0)],
        latency: 0,
        rendered: HowRendered::default(),
    };
    let rows = balance(&measured, kick()).unwrap();
    let read: Vec<(u64, f64)> = rows.iter().map(|row| (row.track.0, row.rel_db)).collect();
    assert_eq!(read, [(2, 3.0), (1, 0.0)]);
    assert_eq!(balance(&measured, TrackId(9)), Err(ListenError::NotMeasured { track: TrackId(9) }));
}

#[test]
fn a_section_is_loud_above_halfway_and_vocal_from_a_quarter_sung() {
    let level = |id: u64, level_db: f64, sung: f64| SectionLevel {
        region: MarkId(id),
        name: "x".to_string(),
        start: 0.0,
        end: 1.0,
        level_db,
        sung,
    };
    let contents = section_contents(&[level(1, -30.0, 0.0), level(2, -10.0, 0.25), level(3, -20.0, 0.2)]);
    let read: Vec<(bool, bool)> = contents.iter().map(|content| (content.loud, content.vocal)).collect();
    assert_eq!(read, [(false, false), (true, true), (false, false)], "-20 is halfway, not above it");
    assert!(section_contents(&[]).is_empty());
}

#[test]
fn render_points_and_render_mix_are_checked() {
    let points = RenderPoints {
        points: vec![Point::post_fader(kick())],
        span: span(),
        folder: None,
        exact: false,
        master: None,
    };
    assert_eq!(ListenAction::RenderPoints(points.clone()).check(), Ok(()));
    let none = RenderPoints { points: vec![], ..points };
    assert_eq!(ListenAction::RenderPoints(none).check(), Err(ListenError::NoPoints));
    assert_eq!(LISTEN_FORMAT, Format::default());
    let mut mix = RenderMix {
        request: RenderRequest::default(),
        change: Vec::new(),
        bypass_signal: true,
        exact: true,
        full: false,
    };
    assert_eq!(ListenAction::RenderMix(mix.clone()).check(), Ok(()));
    mix.request.tail_ms = crate::MAX_TAIL_MS + 1;
    assert!(matches!(ListenAction::RenderMix(mix).check(), Err(ListenError::Render(_))));
}

#[test]
fn the_cache_limit_is_32_gb_unless_set() {
    assert_eq!(cache_limit_bytes(None), 32_768 * 1_048_576);
    assert_eq!(cache_limit_bytes(Some(0)), cache_limit_bytes(None));
    assert_eq!(cache_limit_bytes(Some(10)), 10 * 1_048_576);
}

#[test]
fn live_taps_open_once_up_to_eight_and_never_on_a_block() {
    let taps = LiveTaps::default().open(Point::post_fader(kick()), None).unwrap();
    assert_eq!(taps.taps()[0].keep_s, LIVE_KEEP_S);
    let again = taps.open(Point::post_fader(kick()), Some(60.0)).unwrap();
    assert_eq!(again, taps, "one already open stays as it is");
    let long = LiveTaps::default().open(Point::post_fader(snare()), Some(500.0)).unwrap();
    assert_eq!(long.taps()[0].keep_s, 120.0);
    let block = Point {
        track: kick(),
        at: Tap::BlockPre {
            block: "tone.comp".to_string(),
        },
    };
    assert_eq!(LiveTaps::default().open(block, None), Err(ListenError::NotLive));
    let full = (0..8).fold(LiveTaps::default(), |taps, n| {
        taps.open(Point::post_fader(TrackId(n)), None).unwrap()
    });
    assert_eq!(full.open(Point::post_fader(TrackId(8)), None), Err(ListenError::TooManyTaps));
    assert_eq!(full.close(&Point::post_fader(TrackId(3))).taps().len(), 7);
    assert_eq!(
        full.close(&Point::post_fader(TrackId(30))),
        full,
        "closing what isn't open changes nothing"
    );
}

#[test]
fn a_read_measures_three_seconds_at_most_what_a_tap_keeps() {
    let tap = LiveTap {
        point: Point::post_fader(kick()),
        keep_s: 2.0,
    };
    let read = ReadTaps {
        point: None,
        seconds: None,
    };
    assert_eq!(read.seconds_of(&tap), 2.0);
    let tap = LiveTap { keep_s: 10.0, ..tap };
    assert_eq!(read.seconds_of(&tap), LIVE_READ_S);
    assert_eq!(
        ReadTaps {
            point: None,
            seconds: Some(7.0)
        }
        .seconds_of(&tap),
        7.0
    );
}

#[test]
fn a_tracks_samples_stop_at_96000_values() {
    let mut samples: TrackSamples = serde_json::from_value(serde_json::json!({"track": 1, "span": {"from": 0.0, "to": 12.0}})).unwrap();
    assert_eq!((samples.rate, samples.channels, samples.values()), (8_000, 1, 96_000));
    assert_eq!(samples.check(), Ok(()));
    samples.channels = 2;
    assert_eq!(samples.check(), Err(ListenError::TooManySamples { values: 192_000 }));
    samples.rate = 0;
    assert_eq!(samples.check(), Err(ListenError::BadRate));
    let odd = TrackSamples {
        span: Span::new(0.0, 0.00001),
        rate: 8_000,
        channels: 1,
        ..samples
    };
    assert_eq!(odd.values(), 1, "a part of a frame is a frame");
}

#[test]
fn peaks_are_400_unless_asked_and_4000_at_most() {
    let peaks = |points| TrackPeaks {
        track: kick(),
        span: span(),
        points,
        db: false,
    };
    assert_eq!(
        (peaks(None).count(), peaks(Some(0)).count(), peaks(Some(9_000)).count()),
        (400, 400, 4_000)
    );
    assert_eq!(ListenAction::ReadTrackPeaks(peaks(None)).check(), Ok(()));
}

#[test]
fn a_peak_is_the_loudest_sample_of_its_slice() {
    assert_eq!(peaks_of(&[0.1, -0.5, 0.2, 0.3, -0.05, 0.0], 3), [0.5, 0.3, 0.05]);
    assert_eq!(peaks_of(&[0.4], 2), [0.0, 0.4]);
    assert!(peaks_of(&[], 0).is_empty());
}

#[test]
fn requests_with_nothing_to_check_pass_and_errors_say_why() {
    for action in [
        ListenAction::MeasureSections,
        ListenAction::ReadListenCache,
        ListenAction::ForgetListenCache,
        ListenAction::SetListenCacheLimit { limit_mb: Some(1) },
        ListenAction::CloseLiveTap {
            point: Point::post_fader(kick()),
        },
        ListenAction::ReadLiveTaps(ReadTaps {
            point: None,
            seconds: None,
        }),
    ] {
        assert_eq!(action.check(), Ok(()));
    }
    let action: ListenAction = serde_json::from_str(r#"{"action": "open_live_tap", "point": {"track": 1, "at": "input"}}"#).unwrap();
    assert_eq!(action.check(), Ok(()));
    assert!(ListenError::TooManySamples { values: 100_000 }.to_string().contains("96000"));
    assert!(listen_action_schema().as_value().to_string().contains("read_track_peaks"));
}

#[test]
fn the_fake_answers_what_a_test_tells_it() {
    let fake = FakeListening::new();
    fake.on_close_live_tap(|_| true);
    assert!(fake.close_live_tap(Point::post_fader(kick())));
    assert_eq!(fake.calls().len(), 1);
}

#[test]
fn a_song_s_analysis_takes_a_track_by_name_or_by_id() {
    let by_id: crate::AnalyzeSong = serde_json::from_value(serde_json::json!({"track": 3})).unwrap();
    assert!(by_id.wants_track(TrackId(3), "Snare") && !by_id.wants_track(TrackId(4), "Kick"));
    let by_name: crate::AnalyzeSong = serde_json::from_value(serde_json::json!({"track": "kick", "per_beat": 2})).unwrap();
    assert!(by_name.wants_track(TrackId(4), "Kick In") && by_name.curves() && by_name.per_beat() == 2);
    assert!(
        crate::AnalyzeSong {
            per_beat: Some(3),
            ..Default::default()
        }
        .check()
        .is_err()
    );
    assert!(!crate::AnalyzeSong::default().curves(), "the whole song: summaries only");
}

fn over(range: crate::Range) -> ListenAction {
    let request = RenderRequest {
        range,
        ..RenderRequest::default()
    };
    ListenAction::StartRender(RenderMix {
        request,
        change: Vec::new(),
        bypass_signal: false,
        exact: true,
        full: false,
    })
}

#[test]
fn a_render_over_the_time_selection_renders_the_span_selected() {
    let selected = over(crate::Range::TimeSelection).with_time_selection(Some((81.8, 105.8)));
    assert_eq!(selected, over(crate::Range::Span { from: 81.8, to: 105.8 }));
    // None selected (or nothing between its ends): still asked, so refused as no selection.
    assert_eq!(
        over(crate::Range::TimeSelection).with_time_selection(None),
        over(crate::Range::TimeSelection)
    );
    assert_eq!(
        over(crate::Range::TimeSelection).with_time_selection(Some((4.0, 4.0))),
        over(crate::Range::TimeSelection)
    );
    // Any other range is left as it was.
    assert_eq!(
        over(crate::Range::EachRegion).with_time_selection(Some((1.0, 2.0))),
        over(crate::Range::EachRegion)
    );
}

#[test]
fn comparing_a_fader_between_musical_places_is_a_listening_read() {
    let action: ListenAction = serde_json::from_value(serde_json::json!({
        "action":"compare","span":{"from":{"bar":2},"to":{"marker":"End"}},
        "change":[{"action":"mixer.set_volume","id":1,"gain":0.5}]
    }))
    .unwrap();
    action.check().unwrap();
}
