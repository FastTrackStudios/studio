use super::*;

const EXTENT: Extent = Extent {
    width: 1000.0,
    height: 400.0,
    start: 0.0,
    end: 100.0,
    lanes: 16,
};

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} isn't {b}");
}

#[test]
fn everything_fits_across_and_the_lanes_never_get_too_thin_to_work_on() {
    let all = Camera::all(&EXTENT);
    assert!(all.x_of(0.0) >= 0.0 && all.x_of(100.0) <= 1000.0, "{all:?}");
    close(all.lane, 36.0);
    let few = Camera::all(&Extent { lanes: 2, ..EXTENT });
    close(few.lane, 200.0);
}

#[test]
fn a_zoom_keeps_what_is_under_the_pointer() {
    let camera = Camera {
        from: 20.0,
        zoom: 100.0,
        top: 0.0,
        lane: 40.0,
        gain: 1.0,
    };
    let near = camera.zoomed(4.0, 300.0, &EXTENT);
    close(near.zoom, 400.0);
    close(near.time_at(300.0), camera.time_at(300.0));
    let taller = Camera { top: 80.0, ..camera }.lanes_zoomed(2.0, 100.0, &EXTENT);
    close((100.0 + taller.top) / taller.lane, (100.0 + 80.0) / 40.0);
}

#[test]
fn it_stops_at_the_ends_and_at_a_sample() {
    let camera = Camera::all(&EXTENT);
    close(camera.zoomed(1e-3, 0.0, &EXTENT).zoom, EXTENT.width / 110.0);
    close(camera.zoomed(1e9, 500.0, &EXTENT).zoom, MAX_ZOOM);
    let near = Camera { zoom: 100.0, ..camera };
    let (left, right) = (near.scrolled(-1e9, 0.0, &EXTENT), near.scrolled(1e9, 1e9, &EXTENT));
    close(left.from, -0.5);
    close(right.from, 90.5);
    close(right.top, right.lane * 16.0 - 400.0);
}

#[test]
fn showing_moves_only_when_it_has_to() {
    let camera = Camera {
        from: 10.0,
        zoom: 100.0,
        top: 0.0,
        lane: 40.0,
        gain: 1.0,
    };
    assert_eq!(camera.showing(15.0, &EXTENT), camera);
    close(camera.showing(50.0, &EXTENT).x_of(50.0), 250.0);
    close(camera.centred(50.0, &EXTENT).x_of(50.0), 500.0);
}

#[test]
fn a_lane_is_found_where_it_is_drawn() {
    let camera = Camera {
        from: 0.0,
        zoom: 1.0,
        top: 30.0,
        lane: 40.0,
        gain: 1.0,
    };
    assert_eq!(camera.lane_at(camera.y_of(3) + 1.0), Some(3));
    assert_eq!(camera.lane_at(-31.0), None);
}

#[test]
fn every_action_changes_its_own_part_of_the_view() {
    let view = AudioView::default();
    let kick = TrackId(3);
    let after = [
        AudioEditorAction::SetEditTool { tool: EditTool::Slice },
        AudioEditorAction::OpenFolder { folder: Some(kick) },
        AudioEditorAction::SetTrackAlone { track: kick, alone: true },
        AudioEditorAction::ShowQuantise { on: true },
        AudioEditorAction::ShowJudge { on: true },
        AudioEditorAction::SetAuditionLoop { on: true },
        AudioEditorAction::SetViewFollow { on: true },
        AudioEditorAction::SetQuantise {
            quantise: Quantise {
                grid: Some(12),
                ..Quantise::default()
            },
        },
    ]
    .iter()
    .try_fold(view.clone(), |view, action| view.apply(action))
    .expect("all taken");
    assert_eq!((after.tool, after.folder), (EditTool::Slice, Some(kick)));
    assert!(after.alone.contains(&kick) && after.quantising && after.judging && after.looping && after.following);
    assert_eq!(after.quantise.grid, Some(12));
    let back = after
        .apply(&AudioEditorAction::SetTrackAlone { track: kick, alone: false })
        .expect("taken");
    assert!(back.alone.is_empty());
}

#[test]
fn quantise_settings_that_make_no_sense_are_refused() {
    let set = |quantise| AudioView::default().apply(&AudioEditorAction::SetQuantise { quantise });
    assert_eq!(
        set(Quantise {
            grid: Some(0),
            ..Quantise::default()
        }),
        Err(AudioEditorError::NoGrid)
    );
    assert_eq!(
        set(Quantise {
            swing: 90.0,
            ..Quantise::default()
        }),
        Err(AudioEditorError::OutOfRange)
    );
    assert_eq!(
        set(Quantise {
            strength: f64::NAN,
            ..Quantise::default()
        }),
        Err(AudioEditorError::OutOfRange)
    );
    assert_eq!(
        set(Quantise {
            leave_ms: -1.0,
            ..Quantise::default()
        }),
        Err(AudioEditorError::OutOfRange)
    );
}

#[test]
fn a_key_is_its_name_as_json() {
    let key: AudioKey = serde_json::from_str(r#"{"action":"tool_slice"}"#).expect("a key's name");
    assert_eq!((key, key.tool()), (AudioKey::ToolSlice, Some(EditTool::Slice)));
    assert_eq!(serde_json::to_string(&AudioKey::FitAll).expect("a key"), r#"{"action":"fit_all"}"#);
    assert!(serde_json::from_str::<AudioKey>(r#"{"action":"fly"}"#).is_err());
}

#[test]
fn lanes_never_leave_empty_room_under_them() {
    let few = Extent { lanes: 4, ..EXTENT };
    let shortest = Camera::all(&few).lanes_zoomed(0.1, 0.0, &few);
    close(shortest.lane, 100.0);
    close(shortest.held(&Extent { height: 800.0, ..few }).lane, 200.0);
}

#[test]
fn a_spectrum_is_drawn_over_an_octave_at_least() {
    let view = AudioView::default()
        .apply(&AudioEditorAction::SetDrawn { drawn: Drawn::Both })
        .expect("taken");
    assert!(view.drawn.waveform() && view.drawn.spectrum());
    let set = |low_hz, high_hz, floor_db| {
        let range = SpectralRange { low_hz, high_hz, floor_db };
        view.apply(&AudioEditorAction::SetSpectralRange { range }).map(|view| view.spectral)
    };
    assert_eq!(set(100.0, 5_000.0, -60.0).expect("taken").high_hz, 5_000.0);
    for (low, high, floor) in [
        (100.0, 150.0, -60.0),
        (0.0, 5_000.0, -60.0),
        (100.0, 5_000.0, 0.0),
        (f64::NAN, 5_000.0, -60.0),
    ] {
        assert_eq!(set(low, high, floor), Err(AudioEditorError::NoSpectrum), "{low} {high} {floor}");
    }
}
