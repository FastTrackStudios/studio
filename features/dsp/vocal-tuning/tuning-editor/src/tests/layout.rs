use item::StretchMarker;
use vocal_tuning::{Curve, Scale, ScaleKind};

use super::*;

#[test]
fn a_note_is_where_its_item_plays_it() {
    // From second 1.5 of the recording, twice as fast, at second 10.
    let mut held = item(1, 10.0, 1.5, 1.5);
    held.rate = 2.0;
    let take = take(&held);
    let found = blobs(std::slice::from_ref(&take), &Snap::NATURAL);
    assert_eq!(
        found.iter().map(|blob| (blob.key.note.0, blob.from, blob.to)).collect::<Vec<_>>(),
        [(1, 10.0, 10.25), (2, 10.25, 10.75), (3, 11.25, 11.5)]
    );
    assert_eq!((take.second_at(10.5), take.plays_at(2.5)), (2.5, 10.5));
}

#[test]
fn a_stretched_and_a_reversed_item_find_their_notes_too() {
    let mut stretched = item(1, 10.0, 8.0, 0.0);
    let mark = |position, source| StretchMarker {
        position,
        source,
        slope: 0.0,
    };
    stretched.stretch_markers = vec![mark(0.0, 0.0), mark(4.0, 2.0), mark(8.0, 8.0)];
    let mut reversed = item(2, 0.0, 6.0, 0.0);
    reversed.reversed = true;
    let takes = [take(&stretched), take(&reversed)];
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    near(takes[0].plays_at(1.0), 12.0);
    near(takes[0].plays_at(5.0), 16.0);
    near(takes[1].plays_at(1.0), 5.0);
    let found = blobs(&takes[1..], &Snap::NATURAL);
    near(found[0].from, 4.0);
    near(found[0].to, 5.0);
}

#[test]
fn a_curve_is_read_with_its_silences_and_its_level() {
    let sung = Sung::from(&Curve {
        source: String::new(),
        hop: 0.5,
        pitch: vec![0.0, 57.0, 58.0, 59.0],
        loudness: vec![-90.0, -20.0, -38.0, -20.0],
    });
    assert!(sung.pitch[0].is_nan());
    assert_eq!(sung.level, [0.0, 1.0, 0.5, 1.0]);
    assert_eq!(
        (sung.centre(0.5, 1.5), sung.centre(0.0, 0.2), sung.points(0.6, 9.0)),
        (Some(58.0), None, 2..4)
    );
}

#[test]
fn the_view_stays_on_the_song_and_zooms_about_the_pointer() {
    let extent = scene().borrow().extent.unwrap();
    let camera = Camera::on((4.0, 5.0), (64.0, 64.2), &extent);
    assert!(camera.x_of(4.0) >= 0.0 && camera.x_of(5.0) <= extent.width);
    assert!((0.0..extent.height).contains(&camera.y_of(64.1)));
    let closer = camera.zoomed(2.0, 300.0, &extent);
    assert!((closer.time_at(300.0) - camera.time_at(300.0)).abs() < 1e-9);
    let taller = camera.rows_zoomed(1.5, 100.0, &extent);
    assert!((taller.pitch_at(100.0) - camera.pitch_at(100.0)).abs() < 1e-9);
    let far = camera.scrolled(1e9, 1e9, &extent);
    assert!(far.time_at(0.0) < extent.end && far.pitch_at(0.0) > extent.low - 13.0);
    assert_eq!(camera.showing(camera.time_at(500.0), &extent), camera, "in view: the page stays");
}

#[test]
fn the_scale_is_the_notes_own_until_ones_chosen() {
    let takes = [take(&item(7, 0.0, 10.0, 0.0))];
    let mut view = TuningView::default();
    let own = view.scale_for(&takes, None);
    assert!([57, 59, 64].into_iter().all(|note| own.has(note)), "{own}");
    assert_eq!(view.scale_for(&[], None), Scale::CHROMATIC);
    let song = Some(Scale::new(4, ScaleKind::Minor));
    assert_eq!(Some(view.scale_for(&takes, song)), song, "the song's key, when it has one");
    view.scale = Some(Scale::new(0, ScaleKind::Major));
    assert_eq!(view.scale_for(&takes, song), Scale::new(0, ScaleKind::Major));
}
