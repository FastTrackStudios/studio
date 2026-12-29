//! The play cursor, the edit cursor and the time selection, painted by
//! the canvas, as old Studio's arrangement drew them
//! (`views/arrangement/view/src/cursor.rs` on `main`).
//!
//! The play cursor glides: drawn from [`timeline_editing::cursor::Playhead`]
//! (the last report plus the time since, at the transport's rate), with a
//! trail behind it from where it has actually been ([`Trail`]), a glow, and
//! the line: the look `ReaSmoothPlayhead` documents. A cursor at rest has
//! no trail.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use anyrender::PaintScene;
use kurbo::{Affine, Rect};
use peniko::{Color, ColorStop, ColorStops, Fill, Gradient};
use timeline_editing::cursor::Playhead;
use web_time::Instant;

/// How the play cursor looks: its line, how far its trail and glow reach
/// behind it (pixels) and how strong each starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub line: Color,
    pub width: f64,
    pub trail: f64,
    pub glow: f64,
    pub trail_strength: f32,
    pub glow_strength: f32,
}

impl Look {
    /// A 2 px line in `line` with a hint of a trail: old Studio's was a
    /// 90 px one at 0.28 and a 6 px glow at 0.5, a bright band over an
    /// empty arrangement.
    #[must_use]
    pub fn of(line: Color) -> Look {
        Look {
            line,
            width: 2.0,
            trail: 40.0,
            glow: 4.0,
            trail_strength: 0.1,
            glow_strength: 0.25,
        }
    }
}

/// The play cursor's trail, from where it has actually been: positions
/// against the wall clock, in project seconds (a scroll or a zoom while
/// playing isn't the cursor moving).
#[derive(Clone, Debug, Default)]
pub struct Trail {
    seen: VecDeque<(Instant, f64)>,
}

impl Trail {
    /// The longest the tail ever lags the head.
    pub const MAX_LAG: Duration = Duration::from_millis(1500);

    /// Where the cursor is now. A jump (a seek, a loop) starts the trail
    /// over rather than smearing it across the gap.
    pub fn record(&mut self, now: Instant, at: f64) {
        if let Some(&(then, was)) = self.seen.back() {
            let elapsed = now.saturating_duration_since(then).as_secs_f64();
            if at < was - 1e-4 || at - was > elapsed + 0.25 {
                self.seen.clear();
            }
        }
        self.seen.push_back((now, at));
        while self.seen.len() > 2
            && self
                .seen
                .get(1)
                .is_some_and(|&(t, _)| now.saturating_duration_since(t) >= Self::MAX_LAG)
        {
            self.seen.pop_front();
        }
    }

    /// Where the cursor was `lag` before `now`, or where the trail's
    /// memory starts.
    #[must_use]
    pub fn tail(&self, now: Instant, lag: Duration) -> Option<f64> {
        let (&(t0, x0), rest) = (self.seen.front()?, self.seen.iter().skip(1));
        let Some(horizon) = now.checked_sub(lag) else { return Some(x0) };
        if t0 >= horizon {
            return Some(x0);
        }
        let mut before = (t0, x0);
        for &(t, x) in rest {
            if t >= horizon {
                let span = t.saturating_duration_since(before.0).as_secs_f64();
                let into = horizon.saturating_duration_since(before.0).as_secs_f64();
                let f = if span > 0.0 { into / span } else { 1.0 };
                return Some(f.mul_add(x - before.1, before.1));
            }
            before = (t, x);
        }
        Some(before.1)
    }

    /// How long the trail is on screen, pixels, for a full trail of `full`
    /// at `zoom` pixels a second.
    #[must_use]
    pub fn length(&self, now: Instant, zoom: f64, full: f64) -> f64 {
        if zoom <= 0.0 || full <= 0.0 {
            return 0.0;
        }
        let lag = Duration::from_secs_f64((full / zoom).min(Self::MAX_LAG.as_secs_f64()));
        let (Some(&(_, head)), Some(tail)) = (self.seen.back(), self.tail(now, lag)) else {
            return 0.0;
        };
        ((head - tail) * zoom).clamp(0.0, full)
    }

    /// Whether there's still a trail to draw (the tail catching up after a
    /// stop): what keeps frames coming.
    #[must_use]
    pub fn alive(&self, now: Instant) -> bool {
        let (Some(&(_, head)), Some(tail)) = (self.seen.back(), self.tail(now, Self::MAX_LAG)) else {
            return false;
        };
        head - tail > 1e-6
    }
}

/// The play position, shared with whoever feeds it (the view, from the
/// transport) and read by the canvas each frame.
#[derive(Clone)]
pub struct Play(Rc<RefCell<PlayState>>);

struct PlayState {
    playhead: Playhead,
    trail: Trail,
    /// The last position reported, and when: a position that stops
    /// changing is the transport stopped.
    last: Option<(f64, Instant)>,
    /// How many times it jumped (a seek, a click on the ruler), and when
    /// it last did: a jump is painted at once, however still the rest is.
    jumps: u64,
    jumped_at: Option<Instant>,
}

impl PartialEq for Play {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for Play {
    fn default() -> Self {
        Play(Rc::new(RefCell::new(PlayState {
            playhead: Playhead::stopped(0.0),
            trail: Trail::default(),
            last: None,
            jumps: 0,
            jumped_at: None,
        })))
    }
}

/// How long a position may stand still before the transport counts as
/// stopped (reports come once a frame or so while it plays).
const STILL: Duration = Duration::from_millis(120);

impl Play {
    #[must_use]
    pub fn new() -> Play {
        Play::default()
    }

    /// The transport's position now, in seconds: moving on from the last,
    /// it plays (at one second a second); a jump is a seek.
    pub fn report(&self, seconds: f64, now: Instant) {
        let mut state = self.0.borrow_mut();
        let moved = state.last.is_some_and(|(was, _)| (seconds - was).abs() > 1e-9);
        let forward = state
            .last
            .is_some_and(|(was, then)| seconds > was && seconds - was <= now.saturating_duration_since(then).as_secs_f64() + 0.25);
        if moved && forward {
            if !state.playhead.playing() {
                state.playhead.set_playing(true, 1.0, now);
            }
            state.playhead.report(seconds, 1.0, now);
        } else if moved {
            state.playhead.seek(seconds, now);
            state.jumps += 1;
            state.jumped_at = Some(now);
        } else if state.last.is_none() {
            state.playhead = Playhead::stopped(seconds);
        }
        if moved || state.last.is_none() {
            state.last = Some((seconds, now));
        }
    }

    /// The transport's position now, in seconds, and whether it's playing,
    /// as the transport says (nothing guessed): playing, it glides; stopped,
    /// it's exactly there, and a new place is a jump, painted at once.
    /// Whether it jumped.
    pub fn report_playing(&self, seconds: f64, playing: bool, now: Instant) -> bool {
        let mut state = self.0.borrow_mut();
        if playing {
            if !state.playhead.playing() {
                state.playhead.set_playing(true, 1.0, now);
            }
            state.playhead.report(seconds, 1.0, now);
            state.last = Some((seconds, now));
            return false;
        }
        let was = state.last.map(|(was, _)| was);
        let jumped = state.playhead.playing() || was.is_none_or(|was| (seconds - was).abs() > 1e-9);
        if jumped {
            state.playhead = Playhead::stopped(seconds);
            state.last = Some((seconds, now));
            state.jumps += 1;
            state.jumped_at = Some(now);
        }
        jumped
    }

    /// How many times it has jumped, and when it last did.
    #[must_use]
    pub fn jumps(&self) -> (u64, Option<Instant>) {
        let state = self.0.borrow();
        (state.jumps, state.jumped_at)
    }

    /// Where to draw the cursor now, and how long its trail is (pixels, at
    /// `zoom`, up to `full`); a transport that stopped reporting stops.
    pub fn at(&self, now: Instant, zoom: f64, full: f64) -> (f64, f64) {
        let mut state = self.0.borrow_mut();
        if state.playhead.playing() && state.last.is_some_and(|(_, then)| now.saturating_duration_since(then) > STILL) {
            state.playhead.set_playing(false, 0.0, now);
        }
        let at = state.playhead.at_time(now);
        state.trail.record(now, at);
        (at, state.trail.length(now, zoom, full))
    }

    /// Whether the canvas should keep drawing frames: playing, or a trail
    /// still catching up.
    #[must_use]
    pub fn moving(&self, now: Instant) -> bool {
        let state = self.0.borrow();
        state.playhead.playing() || state.trail.alive(now)
    }
}

/// How many stops a trail's gradient has: the quadratic falloff as a
/// polyline (old Studio's `FALLOFF_STOPS`).
const FALLOFF_STOPS: usize = 8;

/// A trail's opacity `t` of the way from the cursor to its end: quadratic,
/// so it reads as motion rather than a bar following the line.
#[must_use]
pub fn falloff(t: f64) -> f32 {
    let remaining = 1.0 - t.clamp(0.0, 1.0);
    (remaining * remaining) as f32
}

/// The play cursor at `x`, `top` to `bottom`, under `at`: the trail, the
/// glow, then the line; nothing left of `left` (the lanes' edge).
#[allow(clippy::too_many_arguments)]
pub fn paint_play(scene: &mut impl PaintScene, at: Affine, look: Look, trail: f64, x: f64, top: f64, bottom: f64, left: f64) {
    if bottom <= top {
        return;
    }
    let mut ramp = |from: f64, to: f64, peak: f32| {
        let (lo, hi) = (from.min(to).max(left), from.max(to).max(left));
        if hi - lo < 0.5 {
            return;
        }
        let mut stops = ColorStops::new();
        for i in 0..=FALLOFF_STOPS {
            let t = i as f64 / FALLOFF_STOPS as f64;
            stops.push(ColorStop {
                offset: t as f32,
                color: look.line.with_alpha(falloff(t) * peak).into(),
            });
        }
        scene.fill(
            Fill::NonZero,
            at,
            &Gradient::new_linear((from, top), (to, top)).with_stops(stops),
            None,
            &Rect::new(lo, top, hi, bottom),
        );
    };
    if trail > 0.0 {
        ramp(x, x - trail, look.trail_strength);
    }
    if look.glow > 0.0 {
        ramp(x, x - look.glow, look.glow_strength);
    }
    let (l, r) = ((x - look.width / 2.0).max(left), (x + look.width / 2.0).max(left));
    if r > l {
        scene.fill(Fill::NonZero, at, look.line, None, &Rect::new(l, top, r, bottom));
    }
}

/// The time selection as a wash with its edges, and the edit cursor over
/// it, `top` to `bottom`; `x_of` places a second.
#[allow(clippy::too_many_arguments)]
pub fn paint_edit(
    scene: &mut impl PaintScene,
    at: Affine,
    edit: Option<f64>,
    selection: Option<(f64, f64)>,
    colours: (Color, Color),
    x_of: impl Fn(f64) -> f64,
    top: f64,
    bottom: f64,
    left: f64,
) {
    let (cursor, accent) = colours;
    if let Some((start, end)) = selection {
        let (e0, e1) = (x_of(start), x_of(end));
        let (x0, x1) = (e0.max(left), e1.max(left));
        if x1 > x0 {
            scene.fill(Fill::NonZero, at, accent.with_alpha(0.22), None, &Rect::new(x0, top, x1, bottom));
            for edge in [e0, e1].into_iter().filter(|edge| *edge >= left) {
                scene.fill(
                    Fill::NonZero,
                    at,
                    accent.with_alpha(0.85),
                    None,
                    &Rect::new(edge, top, edge + 1.0, bottom),
                );
            }
        }
    }
    if let Some(x) = edit.map(x_of).filter(|x| *x >= left) {
        scene.fill(Fill::NonZero, at, cursor, None, &Rect::new(x, top, x + 1.0, bottom));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_the_play_cursor_lands_exactly_where_it_is_put_and_a_new_place_is_a_jump() {
        let start = Instant::now();
        let play = Play::new();
        assert!(play.report_playing(4.0, false, start), "the first place");
        // A click a little later on the ruler (bar 2, a hair right of where it
        // was): exactly there, never gliding past it as if playing.
        let later = start + Duration::from_millis(200);
        assert!(play.report_playing(4.1, false, later));
        assert_eq!(
            play.at(later + Duration::from_millis(500), 100.0, 50.0).0,
            4.1,
            "still where it was put"
        );
        assert_eq!(play.jumps().0, 2);
        assert!(!play.report_playing(4.1, false, later), "the same place again isn't a jump");
        // Playing, it glides on from what the transport reports.
        assert!(!play.report_playing(4.1, true, later));
        assert!(play.at(later + Duration::from_millis(100), 100.0, 50.0).0 > 4.1, "playing moves on");
        // Stopped again, it's exactly where the transport stopped.
        assert!(play.report_playing(4.2, false, later + Duration::from_millis(100)));
        assert_eq!(play.at(later + Duration::from_secs(1), 100.0, 50.0).0, 4.2);
    }

    #[test]
    fn a_trail_drags_out_behind_a_moving_cursor_and_catches_up_after_a_stop() {
        let start = Instant::now();
        let mut trail = Trail::default();
        // Playing one second a second for a second, sampled every 10 ms.
        for ms in (0..=1000u64).step_by(10) {
            trail.record(start + Duration::from_millis(ms), ms as f64 / 1000.0);
        }
        let now = start + Duration::from_millis(1000);
        // At 100 px/s a 90 px trail is 0.9 s behind: full length.
        assert!((trail.length(now, 100.0, 90.0) - 90.0).abs() < 1.0);
        // Stopped at 1 s: the tail catches up over the next 0.9 s.
        let later = start + Duration::from_millis(1500);
        trail.record(later, 1.0);
        assert!(trail.length(later, 100.0, 90.0) < 50.0, "shorter once stopped");
        assert!(trail.alive(later), "still catching up");
        let done = start + Duration::from_millis(3000);
        trail.record(done, 1.0);
        assert!(!trail.alive(done), "caught up: no trail at rest");
    }

    #[test]
    fn a_jump_starts_the_trail_over() {
        let start = Instant::now();
        let mut trail = Trail::default();
        trail.record(start, 1.0);
        trail.record(start + Duration::from_millis(500), 1.5);
        trail.record(start + Duration::from_millis(510), 30.0);
        assert_eq!(trail.length(start + Duration::from_millis(510), 100.0, 90.0), 0.0);
    }

    #[test]
    fn reports_moving_forward_play_and_standing_still_stops() {
        let play = Play::new();
        let start = Instant::now();
        play.report(2.0, start);
        assert!(!play.moving(start), "one report: stopped");
        play.report(2.016, start + Duration::from_millis(16));
        assert!(play.moving(start + Duration::from_millis(16)), "moving forward: playing");
        // Glides between reports.
        let (at, _) = play.at(start + Duration::from_millis(24), 100.0, 90.0);
        assert!(at > 2.016 && at < 2.03, "{at}");
        // No new position for a while: stopped, the trail catching up then gone.
        let (_, _) = play.at(start + Duration::from_millis(400), 100.0, 90.0);
        let _ = play.at(start + Duration::from_millis(3000), 100.0, 90.0);
        assert!(!play.moving(start + Duration::from_millis(3000)));
    }

    #[test]
    fn the_falloff_is_quadratic() {
        assert_eq!(falloff(0.0), 1.0);
        assert_eq!(falloff(0.5), 0.25);
        assert_eq!(falloff(1.0), 0.0);
    }
}

/// Where the edit cursor and the time selection are (seconds), shared:
/// set by the view as they change, drawn by the moving layer over the lanes
/// (never the lanes: a click moving the edit cursor draws no item again).
/// The edit cursor, the time selection, how many times they've been set,
/// and when they last were.
type EditsNow = (Option<f64>, Option<(f64, f64)>, u64, Option<web_time::Instant>);

#[derive(Clone, Default)]
pub struct Edits(Rc<std::cell::Cell<EditsNow>>);

impl PartialEq for Edits {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Edits {
    #[must_use]
    pub fn new() -> Edits {
        Edits::default()
    }

    /// The edit cursor and the time selection now; a change is counted.
    pub fn set(&self, edit: Option<f64>, selection: Option<(f64, f64)>) {
        let (was_edit, was_selection, changes, _) = self.0.get();
        if (was_edit, was_selection) != (edit, selection) {
            self.0
                .set((edit, selection, changes.wrapping_add(1), Some(web_time::Instant::now())));
        }
    }

    #[must_use]
    pub fn get(&self) -> (Option<f64>, Option<(f64, f64)>) {
        let (edit, selection, _, _) = self.0.get();
        (edit, selection)
    }

    /// How many times they've changed.
    #[must_use]
    pub fn changes(&self) -> u64 {
        self.0.get().2
    }

    /// When they last changed: how long a change takes to be seen.
    #[must_use]
    pub fn changed_at(&self) -> Option<web_time::Instant> {
        self.0.get().3
    }
}
