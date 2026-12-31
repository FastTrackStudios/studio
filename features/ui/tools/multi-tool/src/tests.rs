use tool::{Button, Held, Input, Point, Rect};

use crate::{Capture, Gesture, Pt, Selection, Step, Taper, Zone, apply, marks};

const BOUNDS: Rect = Rect {
    x: 100.0,
    y: 50.0,
    w: 200.0,
    h: 100.0,
};

fn capture(points: &[(f64, f64)]) -> Capture {
    Capture::new(points.iter().map(|&(t, value)| Pt { t, value }).collect(), (0.0, 1.0)).expect("two times")
}

fn ramp() -> Capture {
    capture(&[(10.0, 0.2), (15.0, 0.4), (20.0, 0.6)])
}

fn dragged(zone: Zone, cap: &Capture, amount: f64) -> Vec<(f64, f64)> {
    let round = |n: f64| (n * 1000.0).round() / 1000.0;
    apply(zone, cap, amount, Taper::default(), false)
        .into_iter()
        .map(|point| (round(point.t), round(point.value)))
        .collect()
}

fn press(at: Point, mark: &str) -> Input {
    Input::Press {
        at,
        mark: Some(mark.into()),
        anchors: Vec::new(),
        held: Held::NONE,
        button: Button::Left,
        clicks: 1,
    }
}

fn moved(x: f64, y: f64) -> Input {
    Input::Move {
        at: Point { x, y },
        held: Held::NONE,
    }
}

fn let_go(x: f64, y: f64) -> Input {
    Input::Release {
        at: Point { x, y },
        held: Held::NONE,
    }
}

fn selected(values: Capture) -> impl Fn(u64) -> Option<(Selection, Rect)> {
    move |owner| {
        Some((
            Selection {
                owner,
                values: values.clone(),
            },
            BOUNDS,
        ))
    }
}

#[test]
fn each_zone_does_its_own_transform() {
    let cap = ramp();
    let shapes = [
        (Zone::ScaleTop, 0.5, [(10.0, 0.2), (15.0, 0.5), (20.0, 0.8)]),
        (Zone::ScaleBottom, -0.5, [(10.0, 0.0), (15.0, 0.3), (20.0, 0.6)]),
        (Zone::CompressTop, 0.5, [(10.0, 0.4), (15.0, 0.5), (20.0, 0.6)]),
        (Zone::CompressBottom, -0.5, [(10.0, 0.2), (15.0, 0.3), (20.0, 0.4)]),
        (Zone::TiltLeft, 0.2, [(10.0, 0.4), (15.0, 0.5), (20.0, 0.6)]),
        (Zone::TiltRight, 0.2, [(10.0, 0.2), (15.0, 0.5), (20.0, 0.8)]),
        (Zone::StretchRight, 0.5, [(10.0, 0.2), (17.5, 0.4), (25.0, 0.6)]),
        (Zone::StretchLeft, -0.5, [(5.0, 0.2), (12.5, 0.4), (20.0, 0.6)]),
        (Zone::Move, 0.5, [(15.0, 0.2), (20.0, 0.4), (25.0, 0.6)]),
        (Zone::Warp, 0.5, [(10.0, 0.2), (17.071, 0.4), (20.0, 0.6)]),
    ];
    for (zone, amount, after) in shapes {
        assert_eq!(dragged(zone, &cap, amount), after, "{zone:?}");
        assert_eq!(
            dragged(zone, &cap, 0.0),
            [(10.0, 0.2), (15.0, 0.4), (20.0, 0.6)],
            "{zone:?} not moved"
        );
    }
}

#[test]
fn nothing_leaves_the_range_or_starts_before_zero() {
    for zone in Zone::ALL {
        for amount in [-50.0, -1.0, 1.0, 50.0] {
            for taper in [-4.0, 0.0, 4.0] {
                for point in apply(zone, &ramp(), amount, Taper(taper), taper > 0.0) {
                    assert!((0.0..=1.0).contains(&point.value), "{zone:?} {amount}: {point:?}");
                    assert!(point.t >= 0.0 && point.t.is_finite(), "{zone:?} {amount}: {point:?}");
                }
            }
        }
    }
    assert_eq!(
        dragged(Zone::Move, &ramp(), -5.0),
        [(0.0, 0.2), (5.0, 0.4), (10.0, 0.6)],
        "a move stops at zero with its spacing kept"
    );
}

#[test]
fn values_all_alike_still_tilt_and_scale() {
    let flat = capture(&[(0.0, 0.5), (10.0, 0.5)]);
    assert_eq!(dragged(Zone::TiltRight, &flat, 0.25), [(0.0, 0.5), (10.0, 0.75)]);
    assert_eq!(dragged(Zone::ScaleTop, &flat, 0.5), [(0.0, 0.75), (10.0, 0.75)]);
}

#[test]
fn the_wheel_fades_it_toward_an_end_and_stops_at_even() {
    let to_the_right = apply(Zone::ScaleTop, &ramp(), 1.0, Taper(1.0), false);
    assert_eq!(to_the_right[0].value, 0.2);
    assert!((to_the_right[1].value - 0.5).abs() < 1e-9, "half of it in the middle");
    assert!((to_the_right[2].value - 1.0).abs() < 1e-9);
    assert_eq!(Taper(0.2).turned(1.0), Taper(0.0), "not past even");
    assert_eq!(Taper(0.0).turned(1.0), Taper(-0.25));
    assert_eq!(Taper(4.0).turned(-3.0), Taper(4.0));
}

#[test]
fn the_zones_fill_the_box_without_covering_each_other() {
    let zones = marks(7, BOUNDS);
    assert_eq!(zones.len(), Zone::ALL.len());
    let area: f64 = zones.iter().map(|mark| mark.rect.w * mark.rect.h).sum();
    assert!((area - BOUNDS.w * BOUNDS.h).abs() < 1e-6, "{area}");
    for (n, one) in zones.iter().enumerate() {
        for other in &zones[n + 1..] {
            let (a, b) = (one.rect, other.rect);
            let across = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
            let down = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
            assert!(across < 1e-9 || down < 1e-9, "{} and {}", one.name, other.name);
        }
    }
    assert!(marks(7, Rect { w: 40.0, ..BOUNDS }).is_empty(), "too narrow to take hold of");
}

#[test]
fn a_drag_is_shown_from_the_press_and_done_once() {
    let mut gesture = Gesture::default();
    let selection = selected(ramp());
    assert_eq!(gesture.input(&moved(0.0, 0.0), &selection), None, "the editor's own");
    assert_eq!(
        gesture.input(&press(Point { x: 200.0, y: 60.0 }, "7:scale-top"), &selection),
        Some(Step::Held)
    );
    for y in [30.0, 80.0] {
        gesture.input(&moved(200.0, y), &selection);
    }
    let Some(Step::Shape {
        zone,
        points,
        readout,
        done,
    }) = gesture.input(&let_go(200.0, 10.0), &selection)
    else {
        panic!("a shape")
    };
    assert_eq!((zone, readout.as_str(), done), (Zone::ScaleTop, "Scale +50 %", true));
    assert_eq!(
        points,
        apply(Zone::ScaleTop, &ramp(), 0.5, Taper::default(), false),
        "from the press, not the last step"
    );
    assert_eq!(gesture.input(&let_go(200.0, 10.0), &selection), None, "let go");
}

#[test]
fn a_press_let_go_where_it_was_a_cancel_and_a_changed_selection_write_nothing() {
    let selection = selected(ramp());
    let start = press(Point { x: 200.0, y: 60.0 }, "7:tilt-left");
    let mut gesture = Gesture::default();
    gesture.input(&start, &selection);
    assert_eq!(gesture.input(&let_go(200.0, 60.0), &selection), Some(Step::Cancel));
    gesture.input(&start, &selection);
    assert_eq!(gesture.input(&Input::Cancel, &selection), Some(Step::Cancel));
    assert_eq!(gesture.input(&let_go(200.0, 0.0), &selection), None);
    gesture.input(&start, &selection);
    let theirs = selected(capture(&[(10.0, 0.1), (20.0, 0.6)]));
    assert_eq!(gesture.input(&moved(200.0, 0.0), &theirs), Some(Step::Cancel));
    assert_eq!(gesture.input(&let_go(200.0, 0.0), &selection), None);
}
