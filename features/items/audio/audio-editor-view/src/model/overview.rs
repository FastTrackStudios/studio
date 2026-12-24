//! The strip over the lanes: the whole song across it, where its hits are
//! thickest, and the stretch on show as a window that's dragged, or dragged
//! by an end. Pure: every gesture is a camera from a camera.

use std::rc::Rc;

use audio_editor::{Camera, Extent, MAX_ZOOM};
use item::Item;

use super::look;

/// How near an end of the window takes hold of it, pixels: the mouse's
/// reach and a finger's.
pub const MOUSE: f64 = 7.0;
pub const FINGER: f64 = 22.0;
/// The window is never drawn narrower: there's something to take hold of.
const LEAST: f64 = 14.0;
/// How far the pointer goes before a press is a drag, pixels.
const DRAG: f64 = 2.0;
/// How soon a second press makes a double one, ms.
const TWICE: f64 = 400.0;
/// How many stretches the song is counted in.
const BINS: usize = 480;

/// The first and last second there are to look at: from the song's start.
#[must_use]
pub fn whole(plays: &[Rc<Vec<Item>>]) -> (f64, f64) {
    let (start, end) = look::span(plays.iter().flat_map(|items| items.iter()), |_| true).unwrap_or((0.0, 10.0));
    (start.min(0.0), end)
}

/// What the strip draws of the song: made once a change of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Crowd {
    /// How many hits each stretch has, the fullest 1.
    pub bins: Vec<f32>,
    /// The places worth a listen, as parts of the song's length.
    pub places: Vec<f64>,
}

/// The hits (or slices) at `hits`, counted over `(start, end)`.
#[must_use]
pub fn crowd((start, end): (f64, f64), hits: impl IntoIterator<Item = f64>, places: impl IntoIterator<Item = f64>) -> Crowd {
    let long = (end - start).max(1e-9);
    let part = |at: f64| Some((at - start) / long).filter(|part| (0.0..=1.0).contains(part));
    let mut counts = vec![0u32; BINS];
    for part in hits.into_iter().filter_map(part) {
        counts[((part * BINS as f64) as usize).min(BINS - 1)] += 1;
    }
    let most = counts.iter().copied().max().unwrap_or(0).max(1);
    Crowd {
        bins: counts.into_iter().map(|count| count as f32 / most as f32).collect(),
        places: places.into_iter().filter_map(part).collect(),
    }
}

/// The strip as it's laid out: how wide, over what there is to look at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub wide: f64,
    pub extent: Extent,
}

impl Strip {
    fn seconds_per_px(&self) -> f64 {
        (self.extent.end - self.extent.start).max(0.05) / self.wide.max(1.0)
    }

    #[must_use]
    pub fn x_of(&self, at: f64) -> f64 {
        (at - self.extent.start) / self.seconds_per_px()
    }

    #[must_use]
    pub fn time_at(&self, x: f64) -> f64 {
        self.extent.start + x * self.seconds_per_px()
    }

    /// The window as drawn: the stretch on show, kept to the strip and wide
    /// enough to take hold of.
    #[must_use]
    pub fn window(&self, camera: &Camera) -> (f64, f64) {
        let wide = self.wide.max(0.0);
        let (from, to) = camera.shown(self.extent.width);
        let (a, b) = (self.x_of(from).clamp(0.0, wide), self.x_of(to).clamp(0.0, wide));
        if b - a >= LEAST || wide <= LEAST {
            return (a, b);
        }
        let left = ((a + b - LEAST) / 2.0).clamp(0.0, wide - LEAST);
        (left, left + LEAST)
    }
}

/// What of the window is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Start,
    Middle,
    End,
}

/// The part of the window `(a, b)` at `x`; none, outside it. An end is
/// taken hold of from outside too, and never leaves the middle less than
/// `reach` of its own: a narrow window is all middle.
#[must_use]
pub fn part_at(x: f64, (a, b): (f64, f64), reach: f64) -> Option<Part> {
    let inside = ((b - a - reach) / 2.0).clamp(0.0, reach);
    if x < a - reach || x > b + reach {
        None
    } else if x < a + inside {
        Some(Part::Start)
    } else if x > b - inside {
        Some(Part::End)
    } else {
        Some(Part::Middle)
    }
}

/// `was` with that part of its window carried `by` seconds. An end stops
/// at the song's own, and short of the other end; the other end stays.
#[must_use]
pub fn carried(part: Part, was: Camera, by: f64, extent: &Extent) -> Camera {
    let (from, to) = was.shown(extent.width);
    let least = extent.width / MAX_ZOOM;
    match part {
        Part::Middle => was.scrolled(by * was.zoom, 0.0, extent),
        Part::Start => {
            let now = (from.max(extent.start) + by).min(to - least).max(extent.start);
            was.zoomed((to - from) / (to - now).max(least), extent.width, extent)
        }
        Part::End => {
            let now = (to.min(extent.end) + by).max(from + least).min(extent.end);
            was.zoomed((to - from) / (now - from).max(least), 0.0, extent)
        }
    }
}

/// Held since a press.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Holding {
    part: Part,
    /// Where it was pressed, and the camera then: a drag adds up no errors.
    x: f64,
    was: Camera,
    moved: bool,
}

/// The pointer on the strip, a mouse's or a finger's.
#[derive(Debug, Clone, Default)]
pub struct Grip {
    holding: Option<Holding>,
    /// The last press that wasn't dragged: where, and when, ms.
    last: Option<(f64, f64)>,
}

impl Grip {
    /// Pressed at `x`, `now` ms: outside the window it goes there and is
    /// held; a second press soon after shows all of the song.
    pub fn press(&mut self, x: f64, now: f64, reach: f64, camera: Camera, strip: &Strip) -> Option<Camera> {
        let extent = &strip.extent;
        let twice = self
            .last
            .take()
            .is_some_and(|(at, when)| now - when <= TWICE && (x - at).abs() <= reach);
        if twice {
            self.holding = None;
            return Some(camera.spanning(extent.start, extent.end, extent));
        }
        self.last = Some((x, now));
        let part = part_at(x, strip.window(&camera), reach);
        let gone = part.is_none().then(|| camera.centred(strip.time_at(x), extent));
        self.holding = Some(Holding {
            part: part.unwrap_or(Part::Middle),
            x,
            was: gone.unwrap_or(camera),
            moved: false,
        });
        gone
    }

    /// Moved to `x`; nothing held, nothing.
    pub fn slide(&mut self, x: f64, strip: &Strip) -> Option<Camera> {
        let holding = self.holding.as_mut()?;
        if !holding.moved && (x - holding.x).abs() < DRAG {
            return None;
        }
        holding.moved = true;
        self.last = None;
        Some(carried(
            holding.part,
            holding.was,
            (x - holding.x) * strip.seconds_per_px(),
            &strip.extent,
        ))
    }

    /// Let go of, or taken away.
    pub fn lift(&mut self) {
        self.holding = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hundred seconds in 500 px: 0.2 s a pixel.
    fn strip() -> Strip {
        Strip {
            wide: 500.0,
            extent: Extent {
                width: 1000.0,
                height: 400.0,
                start: 0.0,
                end: 100.0,
                lanes: 4,
            },
        }
    }

    /// 40 to 60 s on show: 200 to 300 px of the strip.
    fn camera() -> Camera {
        Camera {
            from: 40.0,
            zoom: 50.0,
            top: 0.0,
            lane: 100.0,
            gain: 2.0,
        }
    }

    fn shows(camera: Camera, from: f64, to: f64) {
        let shown = camera.shown(1000.0);
        assert!(
            (shown.0 - from).abs() < 1e-6 && (shown.1 - to).abs() < 1e-6,
            "{shown:?}, not {from} to {to}"
        );
        assert_eq!((camera.lane, camera.gain), (100.0, 2.0), "the lanes stay as they are");
    }

    /// Pressed with the mouse at `from`, dragged to `to`.
    fn dragged(from: f64, to: f64) -> Camera {
        let mut grip = Grip::default();
        assert_eq!(grip.press(from, 0.0, MOUSE, camera(), &strip()), None, "taking hold moves nothing");
        grip.slide(to, &strip()).expect("dragged")
    }

    #[test]
    fn the_window_is_the_stretch_on_show() {
        assert_eq!(strip().window(&camera()), (200.0, 300.0));
    }

    #[test]
    fn the_start_dragged_zooms_and_the_end_stays() {
        shows(dragged(202.0, 152.0), 30.0, 60.0);
        shows(dragged(202.0, 252.0), 50.0, 60.0);
        shows(dragged(195.0, 145.0), 30.0, 60.0);
    }

    #[test]
    fn the_end_dragged_zooms_and_the_start_stays() {
        shows(dragged(297.0, 347.0), 40.0, 70.0);
        shows(dragged(297.0, 247.0), 40.0, 50.0);
    }

    #[test]
    fn the_middle_dragged_moves_it() {
        shows(dragged(250.0, 300.0), 50.0, 70.0);
        shows(dragged(250.0, 200.0), 30.0, 50.0);
    }

    #[test]
    fn a_drag_stops_at_the_songs_ends() {
        // As far as the lanes themselves scroll: a twentieth of the view past.
        shows(dragged(250.0, 5000.0), 81.0, 101.0);
        shows(dragged(250.0, -5000.0), -1.0, 19.0);
        shows(dragged(202.0, -5000.0), 0.0, 60.0);
        shows(dragged(297.0, 5000.0), 40.0, 100.0);
    }

    #[test]
    fn an_end_dragged_past_the_other_stops_at_the_closest_zoom() {
        let start = dragged(202.0, 480.0);
        assert!(
            (start.zoom - MAX_ZOOM).abs() < 1.0 && (start.shown(1000.0).1 - 60.0).abs() < 1e-6,
            "{start:?}"
        );
        let end = dragged(297.0, 20.0);
        assert!((end.zoom - MAX_ZOOM).abs() < 1.0 && (end.from - 40.0).abs() < 1e-6, "{end:?}");
    }

    #[test]
    fn a_press_outside_goes_there_and_holds_on() {
        let mut grip = Grip::default();
        shows(grip.press(400.0, 0.0, MOUSE, camera(), &strip()).expect("goes there"), 70.0, 90.0);
        shows(grip.slide(350.0, &strip()).expect("held"), 60.0, 80.0);
        grip.lift();
        assert_eq!(grip.slide(100.0, &strip()), None, "let go of");
    }

    #[test]
    fn two_presses_show_the_whole_song_and_a_drag_between_them_doesnt() {
        let twice = |second: f64, x: f64, drag: Option<f64>| {
            let mut grip = Grip::default();
            grip.press(250.0, 0.0, MOUSE, camera(), &strip());
            if let Some(to) = drag {
                grip.slide(to, &strip());
            }
            grip.lift();
            grip.press(x, second, MOUSE, camera(), &strip())
        };
        let (from, to) = twice(200.0, 252.0, None).expect("all of it").shown(1000.0);
        assert!(from <= 0.0 && to >= 100.0, "{from} to {to}");
        assert_eq!(twice(900.0, 252.0, None), None, "too late");
        assert_eq!(twice(200.0, 270.0, None), None, "too far");
        assert_eq!(twice(200.0, 252.0, Some(260.0)), None, "dragged");
    }

    #[test]
    fn a_hand_that_shakes_drags_nothing() {
        let mut grip = Grip::default();
        grip.press(250.0, 0.0, MOUSE, camera(), &strip());
        assert_eq!(grip.slide(251.0, &strip()), None);
    }

    #[test]
    fn a_finger_reaches_further_and_a_narrow_window_is_all_middle() {
        assert_eq!(part_at(185.0, (200.0, 300.0), MOUSE), None);
        assert_eq!(part_at(185.0, (200.0, 300.0), FINGER), Some(Part::Start));
        assert_eq!(part_at(315.0, (200.0, 300.0), FINGER), Some(Part::End));
        // A tenth of a second on show is half a pixel.
        let near = Camera {
            zoom: 10_000.0,
            ..camera()
        };
        let (a, b) = strip().window(&near);
        assert!((b - a - LEAST).abs() < 1e-9 && a < 200.0 && b > 200.0);
        for x in [a, 200.0, b] {
            assert_eq!(part_at(x, (a, b), FINGER), Some(Part::Middle));
        }
        assert_eq!(part_at(a - 5.0, (a, b), FINGER), Some(Part::Start));
        // At the song's start the window is still whole.
        assert_eq!(strip().window(&Camera { from: 0.0, ..near }), (0.0, LEAST));
    }

    #[test]
    fn the_fullest_stretch_is_the_tallest_and_whats_outside_is_left_out() {
        let crowd = crowd((0.0, 480.0), [0.5, 10.2, 10.4, 480.0, 500.0, -1.0], [240.0, 700.0]);
        assert_eq!(crowd.bins.len(), BINS);
        assert_eq!([0, 1, 10, BINS - 1].map(|bin| crowd.bins[bin]), [0.5, 0.0, 1.0, 0.5]);
        assert_eq!(crowd.places, [0.5]);
        assert!(super::crowd((0.0, 0.0), [], []).bins.iter().all(|bin| *bin == 0.0), "an empty song");
    }
}
