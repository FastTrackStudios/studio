//! Painted while something moves, and not once it's still: a window that
//! asks before each frame, and paints only when told to.

use frame::embed::{PanelLayer, Recording};
use kurbo::Affine;

use super::small;
use crate::PanelSurface;
use effect_face::Held;
use std::sync::Arc;

/// A window at 60 frames a second, painting only when the panel asks.
struct Window {
    panel: PanelSurface,
    t: f64,
    painted: u32,
}

/// What the panel draws at `t`.
fn drawn(panel: &mut PanelSurface, t: f64) -> Recording {
    let mut canvas = Recording::new();
    panel.paint(&mut canvas, Affine::IDENTITY, t);
    canvas
}

impl Window {
    fn on(package: &Arc<face_library::Package>) -> Window {
        let mut panel = PanelSurface::new(Arc::clone(package));
        panel.show(&Held::new());
        Window { panel, t: 0.0, painted: 0 }
    }

    /// `ms` pass; how many frames were painted in them.
    fn wait(&mut self, ms: f64) -> u32 {
        let (end, before) = (self.t + ms, self.painted);
        while self.t < end {
            self.t += 16.0;
            if self.panel.needs_draw() {
                self.panel.poll(self.t);
                drawn(&mut self.panel, self.t);
                self.painted += 1;
            }
        }
        self.painted - before
    }

    /// It asks for no frame, and drawing one much later draws the same.
    fn assert_at_rest(&mut self, what: &str) {
        assert!(!self.panel.needs_draw(), "{what}: still asking to be painted");
        let now = drawn(&mut self.panel, self.t);
        // The panel's time only goes on.
        self.t += 60_000.0;
        let later = drawn(&mut self.panel, self.t);
        assert!(now == later, "{what}: it asked for no frame, and would have changed");
    }
}

#[test]
fn an_idle_panel_is_painted_once() {
    let mut window = Window::on(&small::package("idle", &small::BENCH_LOOK));
    assert_eq!(window.wait(5000.0), 1);
    window.assert_at_rest("idle");
    // A value from the host: once more.
    window.panel.show(&[("drive".to_string(), 7.0)].into_iter().collect());
    assert_eq!(window.wait(1000.0), 1);
}

#[test]
fn a_panel_waiting_to_fade_in_and_out_is_painted_until_it_has() {
    let mut window = Window::on(&small::package("fades", &small::BENCH_LOOK));
    window.wait(100.0);
    let hidden = drawn(&mut window.panel, window.t);
    let (x, y) = window.panel.centre_of("tone/drive").expect("the drive knob");
    window.panel.pointer(frame::embed::Pointer::Move { x, y }, window.t);
    // 200 ms before it comes, 100 to fade in: nothing is touched meanwhile.
    let painted = window.wait(400.0);
    assert!(painted >= 300 / 16, "{painted} frames");
    window.assert_at_rest("up");
    let up = drawn(&mut window.panel, window.t);
    assert!(up != hidden, "the panel came");
    window.panel.pointer(frame::embed::Pointer::Leave, window.t);
    let painted = window.wait(2000.0);
    assert!((400 / 16..600 / 16).contains(&painted), "{painted} frames");
    window.assert_at_rest("gone");
    assert!(drawn(&mut window.panel, window.t) == hidden, "and it went");
}

#[test]
fn a_meter_falls_to_rest_after_its_last_reading() {
    let mut window = Window::on(&small::package("falls", &small::BENCH_LOOK));
    window.wait(100.0);
    let empty = drawn(&mut window.panel, window.t);
    window.panel.feed("input", &[-6.0, -6.0], window.t);
    // Its peak holds, then falls at 24 dB a second.
    window.wait(1000.0);
    assert!(window.panel.needs_draw(), "still falling");
    window.wait(6500.0);
    window.assert_at_rest("fallen");
    assert!(drawn(&mut window.panel, window.t) == empty);
    // Silence, over and over, is no news.
    window.panel.feed("input", &[-120.0, -120.0], window.t);
    window.wait(200.0);
    let painted: u32 = (0..100)
        .map(|_| {
            window.panel.feed("input", &[-120.0, -120.0], window.t);
            window.wait(16.0)
        })
        .sum();
    assert_eq!(painted, 0);
}

/// How often what moves is painted in a second of a 240 Hz screen, with
/// `each` done to the panel before every frame.
fn painted_in_a_second(panel: &mut PanelSurface, from: f64, mut each: impl FnMut(&mut PanelSurface, u32, f64)) -> u32 {
    let mut painted = 0;
    for i in 0..240 {
        let t = from + f64::from(i) * 1000.0 / 240.0;
        each(panel, i, t);
        assert!(panel.needs_draw(), "frames go on while it moves");
        if panel.layer_needs_draw(PanelLayer::Moving, t) {
            panel.paint_layer(PanelLayer::Moving, &mut Recording::new(), Affine::IDENTITY, t);
            painted += 1;
        }
    }
    painted
}

#[test]
fn a_falling_level_is_painted_as_often_as_readings_come_and_the_hand_at_once() {
    let mut window = Window::on(&small::package("rate", &small::BENCH_LOOK));
    window.wait(100.0);
    window.panel.feed("input", &[-6.0, -6.0], window.t);
    let falling = painted_in_a_second(&mut window.panel, window.t, |_, _, _| {});
    assert!((55..=65).contains(&falling), "{falling} times");

    let t = window.t + 1000.0;
    let fed = painted_in_a_second(&mut window.panel, t, |panel, i, t| {
        panel.feed("input", &[-6.0 - f64::from(i % 9), -6.0], t);
    });
    assert!((55..=65).contains(&fed), "{fed} times");

    let turned = painted_in_a_second(&mut window.panel, t + 1000.0, |panel, i, _| {
        panel.show(&[("drive".to_string(), f64::from(i) / 40.0)].into_iter().collect());
    });
    assert_eq!(turned, 240);
}

#[test]
fn a_tail_is_painted_until_it_has_died_away() {
    let mut window = Window::on(&small::dying_away("tail"));
    window.panel.feed("spectrum", &[-10.0; 128], window.t);
    window.wait(200.0);
    let sounding = drawn(&mut window.panel, window.t);
    window.panel.feed("spectrum", &[-90.0; 128], window.t);
    // 80 dB of it: 1.3 s.
    let painted = window.wait(1000.0);
    assert!(painted >= 1000 / 17, "{painted} frames");
    assert!(drawn(&mut window.panel, window.t) != sounding);
    window.wait(1000.0);
    window.assert_at_rest("died away");
}

#[test]
fn what_runs_on_time_never_rests() {
    let look = small::Look {
        lamp: true,
        ..small::BENCH_LOOK
    };
    let mut window = Window::on(&small::package("lamp", &look));
    window.wait(3000.0);
    assert!(window.wait(1000.0) >= 60);
}

/// Every package Studio ships: fed all its feeds and played for a moment,
/// then left alone, it comes to rest (within what [`crate::rest`] gives a
/// picture that runs on time), or its picture really goes on moving (an
/// echo running, a rotor turning).
#[test]
fn every_factory_package_comes_to_rest_or_really_moves() {
    let library = super::library();
    let mut still: Vec<&str> = Vec::new();
    for package in library.packages() {
        let mut window = Window::on(package);
        for (_, feed) in package.face.meters() {
            let values: Vec<f64> = (0..240).map(|i| -20.0 - f64::from(i % 17)).collect();
            window.panel.feed(feed, &values, window.t);
        }
        // Past every meter's fall, without the frames between.
        window.t = 7000.0;
        window.panel.poll(window.t);
        drawn(&mut window.panel, window.t);
        // Ten frames a second are enough to tell.
        for _ in 0..110 {
            window.t += 84.0;
            window.wait(16.0);
            if !window.panel.needs_draw() {
                break;
            }
        }
        if !window.panel.needs_draw() {
            window.assert_at_rest(package.face.id());
            continue;
        }
        let now = drawn(&mut window.panel, window.t);
        if (1..=8).all(|i| drawn(&mut window.panel, window.t + f64::from(i) * 130.0) == now) {
            still.push(package.face.id());
        }
    }
    assert_eq!(still, Vec::<&str>::new(), "these ask to be painted and don't move");
}
