//! An audio item's waveform, drawn from its media's peaks: a known signal
//! (a sine whose loudness grows from 0.1 to 0.9 across the item), drawn
//! headless (`view-test`), measured column by column against what it
//! should be; and what re-renders when the playhead moves (no waveform)
//! and when peaks arrive (the waveform, once).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use media::{Decoded, FakePeakStore, MediaPeaks, PeakStoreRef};
use timeline_view_model::Edit;
use transport::TransportAction;
use view_shell::View;
use view_test::Mounted;

const HZ: u32 = 48_000;
/// The one-track fixture's item: 1 s to 5 s, from the start of its media.
const LENGTH: f64 = 4.0;
const SIZE: (u32, u32) = (960, 320);

/// The item's loudness `fraction` of the way across it.
fn loudness(fraction: f64) -> f64 {
    0.1 + 0.8 * fraction
}

/// Four seconds: a 200 Hz sine at [`loudness`] on the left, silence on the right.
fn peaks() -> MediaPeaks {
    let frames = (LENGTH * f64::from(HZ)) as usize;
    let left = (0..frames)
        .map(|n| (loudness(n as f64 / frames as f64) * (std::f64::consts::TAU * 200.0 * n as f64 / f64::from(HZ)).sin()) as f32)
        .collect();
    MediaPeaks::of(&Decoded::new(HZ, HZ, vec![left, vec![0.0; frames]]))
}

/// A peak store holding `held` for the fixture's media, at `version`.
fn store(held: Arc<Mutex<Option<Arc<MediaPeaks>>>>, version: Arc<AtomicU64>) -> PeakStoreRef {
    let fake = FakePeakStore::new();
    fake.on_peaks(move |id| {
        if id.0 == "media/Guitar DI.wav" {
            held.lock().unwrap().clone()
        } else {
            None
        }
    });
    fake.on_version(move || version.load(Ordering::Relaxed));
    Arc::new(fake)
}

/// The peaks the fake store holds (none: not made yet).
type Held = Arc<Mutex<Option<Arc<MediaPeaks>>>>;

fn mounted(held: Option<MediaPeaks>) -> (Mounted, Held, Arc<AtomicU64>) {
    let version = Arc::new(AtomicU64::new(u64::from(held.is_some())));
    let held = Arc::new(Mutex::new(held.map(Arc::new)));
    let view = Mounted::with_peaks(
        View::Arrangement,
        view_fixtures::one_track(),
        SIZE,
        store(held.clone(), version.clone()),
    );
    (view, held, version)
}

/// The waveform's box (its item page's `%peaks` slot, as published):
/// left, top, width, height, and its points.
fn waveform_box(view: &Mounted) -> Option<(f32, f32, f32, f32, usize)> {
    let geometry = view.geometry();
    let slot = geometry.of_kind("item%peaks").next()?;
    let (x, y, w, h) = view.anchor(&slot.id)?;
    Some((x, y, w, h, slot.num("points") as usize))
}

fn luma(pixels: &[u8], width: u32, (x, y): (u32, u32)) -> f32 {
    let at = 4 * (y * width + x) as usize;
    0.2126 * f32::from(pixels[at]) + 0.7152 * f32::from(pixels[at + 1]) + 0.0722 * f32::from(pixels[at + 2])
}

/// The `w`×`h` pixels from `(x, y)` of a picture `width` wide.
fn crop(pixels: &[u8], width: u32, (x, y, w, h): (u32, u32, u32, u32)) -> Vec<u8> {
    let row = |y: u32| (4 * (y * width + x)) as usize;
    (y..y + h)
        .flat_map(|y| pixels[row(y)..row(y) + 4 * w as usize].iter().copied())
        .collect()
}

#[test]
fn the_drawn_waveform_follows_the_signals_loudness() {
    let (mut view, _, _) = mounted(Some(peaks()));
    let (wx, wy, ww, wh, points) = waveform_box(&view).expect("the item draws a waveform");
    let (ix, iy, iw, ih) = view.anchor("item:1").expect("the item");
    assert!(ww > 100.0 && wh > 10.0, "a waveform box of {ww}×{wh}");
    let (width, height, pixels) = view.pixels();
    // The item's own colour: the end of its label row, where no text is.
    let body = luma(&pixels, width, ((ix + iw - 4.0) as u32, (iy + 5.0) as u32));
    let pixel = 1.0 / (wh / 2.0 * 0.96);
    let mut measured = Vec::new();
    for column in (4..(ww as u32).saturating_sub(4)).step_by(8) {
        let x = wx as u32 + column;
        // (The body is the lanes' ground seen through the item's colour: a
        // column a grid line or the name runs through isn't measured.)
        if (luma(&pixels, width, (x, (iy + 5.0) as u32)) - body).abs() > 10.0 {
            continue;
        }
        // The waveform stands apart from the body (the item's full colour
        // over its muted body): count its pixels.
        let marked = (wy as u32..(wy + wh) as u32)
            .filter(|y| *y < height && (luma(&pixels, width, (x, *y)) - body).abs() > 10.0)
            .count();
        let drawn = marked as f32 / 2.0 * pixel;
        // Each point is its slice's loudest: the loudness at the slice's end.
        let fraction = f64::from(column) / f64::from(ww);
        let slice = (fraction * points as f64).floor() + 1.0;
        let wanted = loudness((slice / points as f64).min(1.0)) as f32;
        assert!(
            (drawn - wanted).abs() <= 3.0 * pixel + 0.02,
            "column {column}: drawn {drawn}, wanted {wanted}"
        );
        measured.push(drawn);
    }
    assert!(measured.len() > 20);
    assert!(measured.first() < measured.last(), "it grows");
    // The item alone: the panel and the tool bar beside it are other tests'.
    let item = crop(&pixels, width, (ix as u32, iy as u32, iw as u32, ih as u32));
    headless_window::assert_pixels("waveform-growing", (iw as u32, ih as u32, item), 0.01);
}

#[test]
fn a_playhead_moving_re_renders_no_waveform() {
    let (mut view, _, _) = mounted(Some(peaks()));
    assert!(waveform_box(&view).is_some());
    let rendered = view.rendered(|view| {
        view.run(Edit::Transport(TransportAction::Seek { seconds: 3.0 })).unwrap();
        view.run(Edit::Transport(TransportAction::Play)).unwrap();
        for _ in 0..30 {
            view.tick(33.0);
        }
    });
    assert!(view.playhead() > 3.5, "it played: {}", view.playhead());
    assert!(!rendered.iter().any(|(part, _)| *part == "waveform"), "{rendered:?}");
}

#[test]
fn peaks_arriving_draw_that_items_waveform_once() {
    let (mut view, held, version) = mounted(None);
    let rendered = view.rendered(|view| {
        *held.lock().unwrap() = Some(Arc::new(peaks()));
        version.store(1, Ordering::Relaxed);
        view.tick(16.0);
        view.tick(16.0);
    });
    assert_eq!(
        rendered,
        [("waveform", 1), ("arrangement", 1)],
        "only the waveform, once (the arrangement once, to hand the canvas its lanes)"
    );
}

#[test]
fn an_item_whose_media_is_offline_is_drawn_offline_until_relinked() {
    // Its media isn't here and nor are its peaks: the found file's are.
    let held = Arc::new(Mutex::new(Some(Arc::new(peaks()))));
    let peaks_store = {
        let fake = FakePeakStore::new();
        let held = held.clone();
        fake.on_peaks(move |id| {
            if id.0 == "media/Guitar DI.wav" {
                None
            } else {
                held.lock().unwrap().clone()
            }
        });
        fake.on_version(|| 1);
        Arc::new(fake)
    };
    let media = media::FakeMediaStore::new();
    media.on_availability(|id| {
        if id.0 == "media/Guitar DI.wav" {
            media::Availability::Offline
        } else {
            media::Availability::Here
        }
    });
    let mut view = Mounted::with_media(View::Arrangement, view_fixtures::one_track(), SIZE, peaks_store, Arc::new(media));
    assert!(view.anchor_of("item", "offline", "media/Guitar DI.wav").is_some(), "drawn offline");
    assert!(waveform_box(&view).is_none(), "with no waveform");
    // Relinked (as `audio_item.relink` leaves it): the item plays found media.
    let item = view.project().items.get(item::ItemId(1)).cloned().unwrap();
    let mut audio = audio_item::AudioItem::from_data(&item.data).unwrap();
    audio.source = "Found/Guitar DI.wav".into();
    view.run(Edit::Project(
        item::ItemAction::SetItemData {
            id: item.id,
            data: audio.to_data(),
        }
        .into(),
    ))
    .unwrap();
    assert!(view.anchor_of("item", "offline", "media/Guitar DI.wav").is_none());
    assert!(waveform_box(&view).is_some(), "its waveform back");
}

#[test]
fn an_item_whose_media_is_offline_draws_the_peaks_its_session_carries() {
    // The golden session on a machine without its audio: every item's media
    // is offline, and its waveform is drawn from the peaks beside the session.
    let peaks_store = {
        let fake = FakePeakStore::new();
        fake.on_peaks(|_| Some(Arc::new(peaks())));
        fake.on_version(|| 1);
        Arc::new(fake)
    };
    let media = media::FakeMediaStore::new();
    media.on_availability(|_| media::Availability::Offline);
    let view = Mounted::with_media(View::Arrangement, view_fixtures::one_track(), SIZE, peaks_store, Arc::new(media));
    assert!(
        view.anchor_of("item", "offline", "media/Guitar DI.wav").is_some(),
        "its media is offline, as tools read it"
    );
    assert!(waveform_box(&view).is_some(), "and its waveform is drawn");
}

#[test]
fn a_looped_wave_marks_each_new_pass() {
    let mut fixture = view_fixtures::one_track();
    let id = view_fixtures::one::ITEM;
    fixture.project = fixture
        .project
        .apply_all(&[
            item::ItemAction::SetRate { id, rate: 4.0 }.into(),
            item::ItemAction::SetLoopSource { id, looped: true }.into(),
            item::ItemAction::TrimItem { id, start: 1.0, end: 5.0 }.into(),
        ])
        .unwrap();
    let held = Arc::new(Mutex::new(Some(Arc::new(peaks()))));
    let mut view = Mounted::with_peaks(View::Arrangement, fixture, SIZE, store(held, Arc::new(AtomicU64::new(1))));
    let (x, _, w, _) = view.anchor("item:1").unwrap();
    let (_, y, _, h, _) = waveform_box(&view).unwrap();
    let picture = view.pixels();
    if let Some(path) = std::env::var_os("LOOP_PICTURE") {
        headless_window::write_png(
            std::path::Path::new(&path),
            &headless_window::Picture {
                width: picture.0,
                height: picture.1,
                rgba: picture.2.clone(),
            },
        )
        .unwrap();
    }
    let light = |x: f32| luma(&picture.2, picture.0, (x as u32, (y + h - 2.0) as u32));
    for pass in 1..4 {
        let edge = x + w * pass as f32 / 4.0;
        let foot = (-2..=2).map(|i| light(edge + i as f32)).fold(0.0_f32, f32::max);
        assert!(foot > light(edge + 6.0) + 75.0, "pass {pass}: {foot} beside {}", light(edge + 6.0));
    }
}
