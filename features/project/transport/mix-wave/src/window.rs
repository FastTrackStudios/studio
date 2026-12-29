//! The wave drawn as the phone app draws it (Blitz), and touched.
//! `WAVE_SHOTS=<folder>` keeps the pictures.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use audio_item::AudioItem;
use dioxus::prelude::*;
use headless_window::Headless;
use item::ItemId;
use media::{Decoded, MediaPeaks};
use project::ProjectState;
use track::{Track, TrackId};

use crate::{Lit, MixWave, SCALE, Shapes, Travels};

const ROOM: (u32, u32) = (402, 140);

thread_local! {
    // layout:allow(static) where a test's window sent the song, read after
    static WENT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) where the song is, seconds
    static AT: Cell<f64> = const { Cell::new(0.0) };
    // layout:allow(static) where the host has the song on its way to
    static ON_ITS_WAY: Cell<Option<f64>> = const { Cell::new(None) };
}

/// A minute of beats that die away.
fn song() -> ProjectState {
    let item = AudioItem::new("beat.wav").item(ItemId(10), TrackId(1), 0.0, 60.0);
    ProjectState::from_parts([Track::new(TrackId(1), "Drums")], [item])
}

fn beats() -> Arc<MediaPeaks> {
    const HZ: u32 = 4_000;
    let heard = (0..HZ * 60)
        .map(|n| (1.0 - (n as f32 / HZ as f32 * 0.7).fract()).powi(2) * if n % 2 == 0 { 0.8 } else { -0.8 })
        .collect();
    Arc::new(MediaPeaks::of(&Decoded::new(HZ, HZ, vec![heard])))
}

#[component]
fn Held() -> Element {
    let project = use_signal(song);
    let mut playhead = use_signal(|| AT.get());
    let finger = use_signal(|| ON_ITS_WAY.get());
    let known = use_signal(|| 0_u64);
    let peaks = use_hook(beats);
    let of = use_callback(move |_| Some(peaks.clone()));
    let go = use_callback(move |to: f64| {
        playhead.set(to);
        WENT.with_borrow_mut(|went| went.push(to));
    });
    let shapes = Some(Shapes { of, version: known.into() });
    rsx! {
        div { style: "position:absolute; inset:0; background:#0b0c0f; color:#fff; font:500 13px system-ui, sans-serif;",
            MixWave { project, playhead, finger, shapes, width: f64::from(ROOM.0), height: 104.0, top: 26.0, on_go: go,
                Lit { from: 24.0, to: 40.0, colour: "#ffb48f", top: 26.0 }
                Travels { at: 24.0, "Chorus" }
                Travels { at: 59.0, "Outro" }
            }
        }
    }
}

fn opened(at: f64) -> Headless {
    AT.set(at);
    WENT.take();
    let mut window = Headless::new(VirtualDom::new(Held), ROOM, 0.0);
    window.settle(0.0);
    window.settle(50.0);
    window
}

fn keep(window: &mut Headless, name: &str) {
    if let Some(folder) = std::env::var_os("WAVE_SHOTS") {
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
}

#[test]
fn what_is_on_the_wave_is_where_the_song_has_it() {
    let mut window = opened(30.0);
    keep(&mut window, "wave.png");
    assert!(window.find("[data-mix-wave-at=0:30]").is_some());
    assert!(window.find("[data-mix-wave-known=true]").is_some(), "it has a shape");
    let left = |window: &Headless, at: &str| window.find(&format!("[data-mix-wave-travels={at}]")).map(|found| found.0);
    let x = left(&window, "24").expect("in sight");
    assert!((x - (201.0 - 6.0 * SCALE as f32)).abs() < 1.0, "{x}");
    assert_eq!(left(&window, "59"), None, "too far on");
    let (from, _, wide, _) = window.find("[data-mix-wave-lit]").expect("lit");
    assert!((from - x).abs() < 1.0 && (wide - 16.0 * SCALE as f32).abs() < 1.0, "{from} {wide}");
}

#[test]
fn a_mouse_passing_over_it_leaves_the_hosts_place_alone() {
    ON_ITS_WAY.set(Some(35.0));
    let mut window = opened(30.0);
    for (n, at) in [(250.0, 60.0), (230.0, 60.0), (230.0, 400.0)].into_iter().enumerate() {
        window.move_to(at, false, n as f64 * 10.0);
    }
    window.settle(40.0);
    ON_ITS_WAY.set(None);
    assert!(window.find("[data-mix-wave-at=0:35]").is_some());
}

#[test]
fn a_finger_moves_the_song_and_a_press_goes_there() {
    let mut window = opened(30.0);
    window.down((250.0, 60.0), 0.0);
    window.move_to((230.0, 400.0), true, 10.0);
    window.move_to((204.0, 400.0), true, 20.0);
    window.settle(25.0);
    assert!(WENT.with_borrow(Vec::is_empty), "not before it lets go");
    assert!(window.find("[data-mix-wave-at=0:35]").is_some(), "but it's seen");
    window.up((204.0, 400.0), 30.0);
    window.settle(40.0);
    window.down((121.0, 60.0), 1_000.0);
    window.up((121.0, 60.0), 1_020.0);
    window.settle(1_040.0);
    assert_eq!(WENT.take(), [35.0, 25.0]);
}
