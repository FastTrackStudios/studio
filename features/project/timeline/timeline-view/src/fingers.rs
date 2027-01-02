//! The arrangement by finger: what `timeline_view_model::fingers` reads in
//! the touches, done here. A scroll, a fling and a pinch move the view the
//! way the wheel does (the canvas's camera, no render); a tap places the
//! playhead; and what a finger holds is handed to the same functions the
//! mouse's events are, pressed where a mouse would press for it, so a move,
//! a trim or a fade by finger is the mouse's, snapped, previewed and undone
//! alike.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::InteractionLocation as _;
use timeline::TimelineAction;
use timeline_view_model::fingers::seen::{Room, Seen, eased};
use timeline_view_model::fingers::{Fingers, Fling, Holds, REST_MS, STILL_PX, Said, TWICE_MS, aim};
use timeline_view_model::tools::{SceneRef, Target};
use tool::{Button, Geometry, Held, Point};

use crate::arrangement_menu::Menu;
use crate::arrangement_view::Pointing;
use crate::prelude::*;

/// How often the lanes fly or glide a step on, milliseconds: a screen's 120
/// a second.
const STEP_MS: u64 = 8;
/// How long the lanes take to an item and back, milliseconds.
const GLIDE_MS: f64 = 220.0;

/// What a finger does to the view: as the last render handed it.
#[derive(Clone)]
pub(crate) struct Does {
    pub panel: Option<Panel>,
    pub pointing: Pointing,
    /// The gesture under way dropped, nothing changed (Escape's).
    pub drop_it: Rc<dyn Fn()>,
    /// The tracks of edited kits: what's on them is held only after a rest,
    /// so a scroll begun slowly doesn't drag a kit off its place.
    pub edited: Rc<std::collections::BTreeSet<track::TrackId>>,
    /// A view's move, drawn on the canvas's next frame.
    pub move_view: Callback<TimelineAction>,
    pub scene: SceneRef,
    pub geometry: Rc<dyn Fn() -> Option<std::sync::Arc<Geometry>>>,
    /// A place in the window, in the lanes' own coordinates.
    pub lanes_at: Rc<dyn Fn(f64, f64) -> Option<Point>>,
    /// The lanes' corner (below the ruler, beside the track panel) in the
    /// window, and the room there.
    pub corner: Rc<dyn Fn() -> (f64, f64)>,
    pub room: Room,
    /// The playhead placed at so many seconds; `true`: and what's selected let go.
    pub place: Callback<(f64, bool)>,
    /// The time on the grid the view snaps to.
    pub snapped: Rc<dyn Fn(f64) -> f64>,
    pub playing: Option<ReadSignal<bool>>,
    pub playhead: ReadSignal<f32>,
    /// Whether the view follows the playhead, and what sets it.
    pub following: bool,
    pub follow: Callback<bool>,
    /// The menu a press opens.
    pub menu: Signal<Option<Menu>>,
}

/// The fingers on one arrangement, kept from render to render.
#[derive(Clone, Default)]
pub(crate) struct Hand(Rc<Kept>);

#[derive(Default)]
struct Kept {
    fingers: RefCell<Fingers>,
    start: Cell<Option<Point>>,
    anchor: Cell<Option<(track::TrackId, f64)>>,
    dragging_panel: Cell<Option<f32>>,
    began: Cell<Option<web_time::Instant>>,
    does: RefCell<Option<Does>>,
    /// The flight or glide under way; another takes over with the next number.
    flight: Cell<u32>,
    flying: Cell<bool>,
    /// From the finger to the place it holds, pixels: an edge is held by the
    /// edge, wherever beside it the finger came down.
    beside: Cell<(f64, f64)>,
    /// The furthest left it goes, in the window: a track's drag stays on
    /// the panel.
    least: Cell<f64>,
    /// The track's level it slides, while it does.
    slide: Cell<Option<Slide>>,
    /// The level the last tap was on: another there is two on it.
    tapped: Cell<Option<aim::Level>>,
    /// The view before two taps brought an item near, and as they left it.
    near: Cell<Option<(Seen, Seen)>>,
    /// The tap that waits to be sure it's only one.
    waits: Cell<u32>,
    /// A finger has moved the view, and it hasn't come to rest yet.
    left: Cell<bool>,
    /// It was a finger that took the view away from the playhead.
    lost: Cell<bool>,
}

/// A track's level under a finger that goes along its line: the desktop's
/// own drag of a volume, up as far as the finger has gone to the right.
#[derive(Clone, Copy)]
struct Slide {
    level: aim::Level,
    /// Where a mouse pressed for it, in the window.
    on: (f64, f64),
    /// Where across the finger had gone as far as one that is still goes: the
    /// level goes on from what it was there, and never leaps to the finger.
    from: f64,
}

/// The fingers down now, in the window.
fn points(event: &TouchEvent) -> Vec<Point> {
    let touches = event.touches().into_iter().map(|finger| finger.client_coordinates());
    touches.map(|at| Point { x: at.x, y: at.y }).collect()
}

impl Hand {
    pub fn panning(&self) -> bool {
        self.0.left.get() || self.0.flying.get()
    }

    /// What a finger does from now on.
    pub fn does(&self, does: Does) {
        *self.0.does.borrow_mut() = Some(does);
    }

    /// The lanes stop where they are: a mouse or a wheel has them.
    pub fn stops(&self) {
        if self.halts() {
            self.settles();
        }
    }

    /// No flight goes on. Whether one was under way.
    fn halts(&self) -> bool {
        self.0.flight.set(self.0.flight.get().wrapping_add(1));
        self.0.flying.replace(false)
    }

    /// The view is where the fingers left it: a playhead out of sight isn't
    /// followed any more, and one brought back into sight is again.
    fn settles(&self) {
        let Some(does) = self.doing().filter(|_| self.0.left.replace(false)) else {
            return;
        };
        let shown = shows_playhead(&does, seen(&does));
        if does.following {
            self.0.lost.set(!shown);
        }
        if does.following && !shown {
            does.follow.call(false);
        } else if !does.following && shown && self.0.lost.replace(false) {
            does.follow.call(true);
        }
    }

    fn now(&self) -> f64 {
        let began = self.0.began.get().unwrap_or_else(web_time::Instant::now);
        self.0.began.set(Some(began));
        began.elapsed().as_secs_f64() * 1000.0
    }

    /// Out of the cell, so what it does may render the view, which sets it.
    fn doing(&self) -> Option<Does> {
        self.0.does.borrow().clone()
    }

    /// Keep the lane under a resting finger in place when another control
    /// opens or closes a folder above it.
    pub fn anchor(&self, folded: &[track::TrackId]) -> Option<(track::TrackId, f64)> {
        let does = self.doing()?;
        if does.panel.as_ref()?.folded == folded {
            return None;
        }
        self.0.anchor.take()
    }

    /// Whether an edited kit's lane is under a finger at `at`.
    fn is_edited(&self, at: Point) -> bool {
        let Some(does) = self.doing().filter(|does| !does.edited.is_empty()) else {
            return false;
        };
        Self::lane_at(&does, at).is_some_and(|(track, _)| does.edited.contains(&track))
    }

    fn row_at(&self, at: Point) -> Option<(track::TrackId, f64)> {
        let does = self.doing()?;
        does.panel.as_ref()?;
        Self::lane_at(&does, at)
    }

    fn lane_at(does: &Does, at: Point) -> Option<(track::TrackId, f64)> {
        let on = (does.lanes_at)(at.x, at.y)?;
        let geometry = (does.geometry)()?;
        let lane = geometry
            .of_kind("lane")
            .find(|lane| (0.0..lane.rect.h).contains(&(on.y - lane.rect.y)))?;
        Some((track::TrackId(lane.id.strip_prefix("lane:")?.parse().ok()?), lane.rect.y))
    }

    pub fn down(&self, event: &TouchEvent) {
        // Ours: no page under it scrolls, and no mouse is made of it.
        event.prevent_default();
        let (down, caught) = (points(event), self.halts());
        self.0.start.set(match *down {
            [at] => Some(at),
            _ => None,
        });
        self.0.anchor.set(self.0.start.get().and_then(|at| self.row_at(at)));
        self.settle_panel();
        let holds = match *down {
            [at] if self.doing().is_some_and(|does| self.folder(&does, at).is_some()) => Holds::Rested,
            [at] if self.level(at).is_some() => Holds::Along,
            [at] if self.held(at).is_some() && !self.is_edited(at) => Holds::Still,
            _ => Holds::Rested,
        };
        let said = self.0.fingers.borrow_mut().down(&down, self.now(), holds, caught);
        self.act(said);
    }

    pub fn moved(&self, event: &TouchEvent) {
        event.prevent_default();
        let said = self.0.fingers.borrow_mut().moved(&points(event), self.now());
        self.act(said);
    }

    pub fn up(&self, event: &TouchEvent) {
        event.prevent_default();
        self.0.anchor.set(None);
        let said = self.0.fingers.borrow_mut().up(event.touches().len(), self.now());
        if !self.settle_panel() {
            self.act(said);
        }
        if event.touches().is_empty() && !self.0.flying.get() {
            self.settles();
        }
    }

    pub fn cancelled(&self) {
        self.0.anchor.set(None);
        self.settle_panel();
        let said = self.0.fingers.borrow_mut().cancelled();
        self.act(said);
        self.settles();
    }

    /// Where a mouse would press for what a finger at `at` can hold: what's
    /// selected in the lanes, a knob in the track panel.
    fn held(&self, at: Point) -> Option<Point> {
        let does = self.doing()?;
        let on = (does.lanes_at)(at.x, at.y)?;
        if on.x < 0.0 {
            return aim::knob((does.geometry)()?.as_ref(), on);
        }
        // Nothing selected, nothing to look for: the geometry isn't asked
        // (read at a new zoom, it's worked out again).
        if on.y < 0.0 || does.scene.borrow().timeline.presence.items.is_empty() {
            return None;
        }
        aim::held((does.geometry)()?.as_ref(), on)
    }

    /// The track's level a finger at `at` can slide, and where that is in
    /// the lanes' own coordinates.
    fn level(&self, at: Point) -> Option<(aim::Level, Point)> {
        let does = self.doing()?;
        let on = (does.lanes_at)(at.x, at.y).filter(|on| on.x < 0.0)?;
        Some((aim::level((does.geometry)()?.as_ref(), on)?, on))
    }

    fn settle_panel(&self) -> bool {
        let Some(width) = self.0.dragging_panel.take() else { return false };
        if let Some(mut panel) = self.doing().and_then(|does| does.panel) {
            panel.split.set(Some(panel_stop(width, panel.room)));
        }
        true
    }

    fn act(&self, said: Said) {
        let Some(does) = self.doing() else { return };
        if let Said::Tapped(at) | Said::TappedTwice(at) = &said
            && let Some(panel) = &does.panel
            && let Some(action) = self.folder(&does, *at)
        {
            self.0.waits.set(self.0.waits.get().wrapping_add(1));
            panel.fold.call(action);
            return;
        }
        match said {
            Said::Nothing => {}
            Said::Wait(turn) => {
                let hand = self.clone();
                spawn(async move {
                    futures_timer::Delay::new(Duration::from_millis(REST_MS)).await;
                    let said = hand.0.fingers.borrow_mut().rested(turn);
                    hand.act(said);
                });
            }
            Said::Scrolled(by) => {
                self.0.anchor.set(None);
                if let Some(panel) = &does.panel {
                    let drag = self.0.dragging_panel.get();
                    let pull = drag.map(|_| by.x).or_else(|| panel.pull(&does, self.0.start.get()?, by));
                    if let Some(dx) = pull {
                        let next = (drag.unwrap_or(panel.width) + dx as f32).clamp(0., panel.room);
                        self.0.start.set(None);
                        self.0.dragging_panel.set(Some(next));
                        let mut split = panel.split;
                        split.set(Some(next));
                        return;
                    }
                    if by.x <= by.y.abs() {
                        self.0.start.set(None);
                    }
                }
                self.0.left.set(self.0.left.get() || (by.x != 0.0 && does.room.has_lanes()));
                see(&does, |seen| seen.scrolled(by, &does.room));
            }
            Said::Flung(speed) => self.fly(speed),
            Said::Pinched { across, down, from, to } => {
                let corner = (does.corner)();
                // Over the track panel or the ruler, about the lanes' edge.
                let inside = |at: Point| Point {
                    x: (at.x - corner.0).max(0.0),
                    y: (at.y - corner.1).max(0.0),
                };
                let (from, to) = (inside(from), inside(to));
                see(&does, |seen| seen.pinched((across, down), (from, to), &does.room));
                self.0.left.set(self.0.left.get() || does.room.has_lanes());
            }
            Said::Took(at) => self.take(&does, at),
            Said::Slid { from, to } => self.slide(&does, from, to),
            Said::Moved(at) => {
                (does.pointing.motion)(self.holding(at), Held::default(), true);
            }
            Said::LetGo(at) => {
                let to = self.holding(at);
                // A level where it was is let go of, with nothing to undo.
                if self.0.slide.get().is_some_and(|slide| slide.on == to) {
                    (does.drop_it)();
                } else {
                    (does.pointing.release)(to, Held::default());
                }
            }
            Said::Dropped => (does.drop_it)(),
            Said::Rested(at) => rest(&does, at),
            Said::Tapped(at) => self.tap(&does, at),
            Said::TappedTwice(at) => {
                self.0.waits.set(self.0.waits.get().wrapping_add(1));
                if !self.reset(&does, at) {
                    self.bring_near(&does, at);
                }
            }
        }
    }

    /// Where a mouse would have what's held, for a finger at `at`.
    fn holding(&self, at: Point) -> (f64, f64) {
        if let Some(slide) = self.0.slide.get() {
            return (slide.on.0, slide.on.1 - slide.level.turned(at.x - slide.from));
        }
        let (x, y) = self.0.beside.get();
        ((at.x + x).max(self.0.least.get()), at.y + y)
    }

    /// What's under the finger pressed as a mouse would press it.
    fn take(&self, does: &Does, at: Point) {
        let on = (does.lanes_at)(at.x, at.y).unwrap_or(at);
        // A track by its name, wherever on its row the finger is; its depth
        // in folders by how far to the right the finger goes from there.
        let row = (does.geometry)().and_then(|geometry| aim::grip(&geometry, on));
        let (press, beside, least) = match (self.held(at), row) {
            (Some(place), _) => {
                let beside = (place.x - on.x, place.y - on.y);
                (beside, beside, f64::NEG_INFINITY)
            }
            (None, Some(row)) => {
                let left = row.left + 1.0 - on.x;
                ((row.on.x - on.x, row.on.y - on.y), (left, 0.0), at.x + left)
            }
            (None, None) => ((0.0, 0.0), (0.0, 0.0), f64::NEG_INFINITY),
        };
        self.0.slide.set(None);
        self.0.beside.set(beside);
        self.0.least.set(least);
        (does.pointing.press)((at.x + press.0, at.y + press.1), Held::default(), Button::Left);
        put_menu_away(does);
    }

    /// The level under the finger that came down at `at` pressed as a mouse
    /// would press its knob, and turned as far as it has gone: a page that was
    /// busy may be told of a whole flick at once.
    fn slide(&self, does: &Does, at: Point, to: Point) {
        let Some((level, on)) = self.level(at) else {
            // Gone since the finger came down: nothing is held.
            self.0.fingers.borrow_mut().cancelled();
            return;
        };
        let on = (at.x + level.on.x - on.x, at.y + level.on.y - on.y);
        let gone = to.x - at.x;
        let from = at.x + gone.signum() * gone.abs().min(STILL_PX);
        self.0.slide.set(Some(Slide { level, on, from }));
        (does.pointing.press)(on, Held::default(), Button::Left);
        put_menu_away(does);
        (does.pointing.motion)(self.holding(to), Held::default(), true);
    }

    /// A track's level tapped twice: back to 0 dB, as the desktop's volume
    /// clicked twice. False when the two taps weren't on one.
    fn reset(&self, does: &Does, at: Point) -> bool {
        let first = self.0.tapped.take();
        let Some((level, on)) = self.level(at).filter(|(level, _)| first == Some(*level)) else {
            return false;
        };
        let place = (at.x + level.on.x - on.x, at.y + level.on.y - on.y);
        (does.pointing.double)(place, Held::default(), Button::Left);
        true
    }

    fn folder(&self, does: &Does, at: Point) -> Option<TimelineAction> {
        let panel = does.panel.as_ref().filter(|panel| panel.width == 0.)?;
        let (left, top) = (does.corner)();
        if at.y < top || at.x < left || at.x - left >= 260. {
            return None;
        }
        let on = (does.lanes_at)(at.x, at.y)?;
        let geometry = (does.geometry)()?;
        let lane = geometry
            .of_kind("lane")
            .find(|lane| (0.0..lane.rect.h).contains(&(on.y - lane.rect.y)))?;
        let id = track::TrackId(lane.id.strip_prefix("lane:")?.parse().ok()?);
        let (depth, action) = panel.folders.get(&id)?;
        folder_hit(&panel.pages, lane.text("name"), *depth, at.x - left, on.y - lane.rect.y).then(|| action.clone())
    }

    fn tap(&self, does: &Does, at: Point) {
        self.0.tapped.set(self.level(at).map(|(level, _)| level));
        let Some(on) = (does.lanes_at)(at.x, at.y) else { return };
        let Some(geometry) = (does.geometry)() else { return };
        // The track panel's buttons: pressed and let go.
        if on.x < 0.0 {
            let Some(meant) = aim::control(&geometry, on) else { return };
            let place = (at.x + meant.x - on.x, at.y + meant.y - on.y);
            (does.pointing.press)(place, Held::default(), Button::Left);
            (does.pointing.release)(place, Held::default());
            menu_by_finger(does);
            return;
        }
        let seconds = aim::time(&geometry, on, |at| (does.snapped)(at));
        let keeps = on.y < 0.0 || aim::held(&geometry, on).is_some();
        // Playing, a second tap may still come: bringing an item near is no
        // reason for the song to jump.
        if !does.playing.is_some_and(|playing| *playing.peek()) {
            does.place.call((seconds, !keeps));
            return;
        }
        let (turn, place, hand) = (self.0.waits.get().wrapping_add(1), does.place, self.clone());
        self.0.waits.set(turn);
        spawn(async move {
            futures_timer::Delay::new(Duration::from_millis(TWICE_MS as u64)).await;
            if hand.0.waits.get() == turn {
                place.call((seconds, !keeps));
            }
        });
    }

    /// To the item tapped twice, or back from it; off any item, to the
    /// whole song.
    fn bring_near(&self, does: &Does, at: Point) {
        let Some(on) = (does.lanes_at)(at.x, at.y).filter(|on| on.x >= 0.0 && on.y >= 0.0) else {
            return self.tap(does, at);
        };
        let seen = seen(does);
        let back = self.0.near.take().filter(|(_, left)| left.is_near(seen)).map(|(before, _)| before);
        let to = back.unwrap_or_else(|| {
            let geometry = (does.geometry)();
            let item = geometry.and_then(|geometry| geometry.at(on).into_iter().find(|under| under.kind == "item").map(|item| item.rect));
            let to = item.map_or_else(|| seen.whole(&does.room), |item| seen.framing(item, &does.room));
            self.0.near.set(Some((seen, to)));
            to
        });
        self.0.left.set(true);
        self.on_the_way(move |ms| (seen.towards(to, eased(ms, GLIDE_MS)), ms >= GLIDE_MS));
    }

    /// The lanes go on by themselves, slowing.
    fn fly(&self, speed: Point) {
        let fling = Fling::new(speed);
        let mut gone = Point::default();
        let hand = self.clone();
        self.on_the_way(move |ms| {
            let (Some(does), now) = (hand.doing(), fling.gone(ms)) else {
                return (
                    Seen {
                        zoom: 1.0,
                        rows: 1.0,
                        across: 0.0,
                        down: 0.0,
                    },
                    true,
                );
            };
            let was = seen(&does);
            let by = Point {
                x: now.x - gone.x,
                y: now.y - gone.y,
            };
            gone = now;
            let on = was.scrolled(by, &does.room);
            // At the end both ways, there's no more to fly.
            (on, fling.is_over(ms) || (on == was && ms > 50.0))
        });
    }

    /// The view taken step by step to where `step` has it so many
    /// milliseconds on, until it says it's there or a finger comes.
    fn on_the_way(&self, mut step: impl FnMut(f64) -> (Seen, bool) + 'static) {
        self.halts();
        self.0.flying.set(true);
        let (hand, flight) = (self.clone(), self.0.flight.get());
        spawn(async move {
            let began = web_time::Instant::now();
            loop {
                futures_timer::Delay::new(Duration::from_millis(STEP_MS)).await;
                if hand.0.flight.get() != flight {
                    return;
                }
                let (to, there) = step(began.elapsed().as_secs_f64() * 1000.0);
                if let Some(does) = hand.doing() {
                    see(&does, |_| to);
                }
                if there {
                    hand.0.flying.set(false);
                    hand.settles();
                    return;
                }
            }
        });
    }
}

/// The view as it's drawn now.
fn seen(does: &Does) -> Seen {
    let scene = does.scene.borrow();
    let view = &scene.timeline.view;
    Seen {
        zoom: view.zoom.max(f64::EPSILON),
        rows: view.rows.max(f64::EPSILON),
        across: scene.across,
        down: scene.down,
    }
}

/// Whether the playhead is on screen in `seen`, and not so far across that
/// the page would turn at once.
fn shows_playhead(does: &Does, seen: Seen) -> bool {
    let x = f64::from(*does.playhead.peek()) * seen.zoom - seen.across;
    (0.0..=does.room.width * TURNS).contains(&x)
}

/// The view as `to` has it from where it is.
fn see(does: &Does, to: impl FnOnce(Seen) -> Seen) {
    let was = seen(does);
    for action in to(was).since(was) {
        does.move_view.call(action);
    }
}

/// A long press: the item under it selected, and its menu; a section's or a
/// marker's; a place's, where there's nothing. On anything else, what the
/// right button does there (a track's, an envelope's menu).
fn rest(does: &Does, at: Point) {
    let Some(on) = (does.lanes_at)(at.x, at.y) else { return };
    let Some(geometry) = (does.geometry)() else { return };
    let under = geometry.at(on);
    let is_on = |kind: &str| under.iter().any(|anchor| anchor.kind == kind);
    let offer = |target: Target| {
        let mut menu = does.menu;
        menu.set(Some(Menu {
            target,
            at: Point {
                x: on.x,
                y: at.y - (does.corner)().1,
            },
            rename: false,
            finger: true,
        }));
    };
    if on.x >= 0.0 && on.y >= 0.0 && is_on("item") && !is_on("envelope-lane") {
        // Selected already, it stays as it is, with whatever is beside it.
        if aim::held(&geometry, on).is_none() {
            (does.pointing.press)((at.x, at.y), Held::default(), Button::Left);
            (does.pointing.release)((at.x, at.y), Held::default());
        }
        return offer(Target::Items);
    }
    let named = on.y < 0.0 && under.iter().any(|anchor| MARKS.contains(&&*anchor.id));
    if let Some(mark) = Target::mark_near(&does.scene.borrow(), on.x, aim::REACH).filter(|_| on.x >= 0.0 && named) {
        return offer(mark);
    }
    if on.x >= 0.0 && (named || is_on("ruler") || on.y >= 0.0 && !is_on("envelope-lane")) {
        return offer(Target::Place((does.snapped)(on.x / seen(does).zoom)));
    }
    let to = aim::rested(&geometry, on);
    let place = (at.x + to.x - on.x, at.y + to.y - on.y);
    (does.pointing.press)(place, Held::default(), Button::Right);
    (does.pointing.release)(place, Held::default());
    menu_by_finger(does);
}

/// The menu a rest opened goes: the finger went on, and drags instead.
fn put_menu_away(does: &Does) {
    let mut menu = does.menu;
    if menu.peek().is_some() {
        menu.set(None);
    }
}

/// The menu a finger's press opened, if it opened one, with rows as tall as
/// a finger needs.
fn menu_by_finger(does: &Does) {
    let mut menu = does.menu;
    let open = *menu.peek();
    if let Some(open) = open.filter(|open| !open.finger) {
        menu.set(Some(Menu { finger: true, ..open }));
    }
}

/// The bands of the sections and the markers.
const MARKS: [&str; 2] = ["band:regions", "band:markers"];

/// How far across the lanes the playhead goes before the page turns, and
/// where it's put then.
const TURNS: f64 = 0.85;
const TURNED: f64 = 0.12;

/// After a manual pan, wait for the playhead to enter the new page.
/// When it never left the page, wait until the next turn instead.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) enum Catch {
    #[default]
    Following,
    Outside,
    Inside,
}

impl Catch {
    pub fn panned(self, x: f64, width: f64) -> Self {
        if !(0.0..=width * TURNS).contains(&x) {
            Self::Outside
        } else if self == Self::Outside {
            Self::Following
        } else {
            Self::Inside
        }
    }

    fn waits(self, x: f64, width: f64) -> bool {
        match self {
            Self::Following => false,
            Self::Outside => !(0.0..=width * TURNS).contains(&x),
            Self::Inside => (0.0..=width * TURNS).contains(&x),
        }
    }
}

fn followed(at: f64, zoom: f64, across: f64, width: f64, continuous: bool) -> Option<f64> {
    let x = at * zoom - across;
    if width <= 0.0 || zoom <= 0.0 || !continuous && (0.0..=width * TURNS).contains(&x) {
        return None;
    }
    let fraction = if continuous { 0.5 } else { TURNED };
    let to = (at - width * fraction / zoom).max(0.0);
    ((to * zoom - across).abs() >= 0.5).then_some(to)
}

#[test]
fn follow_waits_for_the_new_page_and_resumes_in_the_chosen_mode() {
    assert_eq!(followed(7., 100., 0., 1000., false), None);
    assert_eq!(followed(7., 100., 0., 1000., true), Some(2.));
    assert_eq!(followed(9., 100., 0., 1000., false), Some(7.8));
    let away = Catch::Following.panned(-50., 1000.);
    assert!(away.waits(-1., 1000.));
    assert!(!away.waits(1., 1000.));
    assert_eq!(away.panned(1., 1000.), Catch::Following);
    let inside = Catch::Following.panned(120., 1000.);
    assert!(inside.waits(800., 1000.));
    assert!(!inside.waits(851., 1000.));
}

/// The playhead kept in sight while the view follows it:

/// a leaf of its own, so a playhead moving renders nothing else.
#[component]
pub(crate) fn Following(
    position: ReadSignal<f32>,
    /// Whether the view follows (`timeline::View::follow`).
    follow: bool,
    continuous: bool,
    mut catch: Signal<Catch>,
    hand: HandProp,
    move_view: Callback<TimelineAction>,
    scene: SceneProp,
) -> Element {
    let mode = use_memo(use_reactive!(|follow, continuous| (follow, continuous)));
    use_effect(move || {
        let at = f64::from(position());
        let (follow, continuous) = mode();
        let pause = catch();
        if !follow {
            if pause != Catch::Following {
                catch.set(Catch::Following);
            }
            return;
        }
        if hand.0.0.left.get() || hand.0.0.flying.get() {
            return;
        }
        let (zoom, across, width) = {
            let scene = scene.0.borrow();
            (scene.timeline.view.zoom, scene.across, scene.lanes_px)
        };
        if pause.waits(at * zoom - across, width) {
            return;
        }
        if pause != Catch::Following {
            catch.set(Catch::Following);
        }
        if let Some(at) = followed(at, zoom, across, width, continuous) {
            move_view.call(TimelineAction::ScrollTo { at });
        }
    });
    rsx! {}
}

/// A view's own cells, handed to its leaf: the same ones every render.
#[derive(Clone)]
pub(crate) struct HandProp(pub Hand);

impl PartialEq for HandProp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0.0, &other.0.0)
    }
}

#[derive(Clone)]
pub(crate) struct SceneProp(pub SceneRef);

impl PartialEq for SceneProp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
pub(crate) struct Panel {
    pub width: f32,
    pub room: f32,
    pub split: Signal<Option<f32>>,
    pub folded: Vec<track::TrackId>,
    pub folders: Rc<std::collections::HashMap<track::TrackId, (u32, TimelineAction)>>,
    pub fold: Callback<TimelineAction>,
    pub pages: ::theme::pages::Pages,
}

impl Panel {
    /// A swipe starting on a caption takes the splitter straight away.
    /// Otherwise the song scrolls first and only the excess moves the panel.
    fn pull(&self, does: &Does, at: Point, by: Point) -> Option<f64> {
        let (left, top) = (does.corner)();
        let x = at.x - left;
        // Keep the screen edge for browser navigation.
        if at.y < top || x + f64::from(self.width) <= 16. || by.x.abs() <= by.y.abs() {
            return None;
        }
        if self.width > 0. {
            return (x <= 30.).then_some(by.x);
        }
        if by.x <= 0. {
            return None;
        }
        let across = seen(does).across;
        if across <= 0. {
            return Some(by.x);
        }
        if let Some(on) = (does.lanes_at)(at.x, at.y)
            && let Some(geometry) = (does.geometry)()
            && geometry
                .of_kind("lane")
                .any(|lane| arrangement_canvas::over_name(&self.pages, lane.text("name"), x, on.y - lane.rect.y))
        {
            return Some(by.x);
        }
        if by.x <= across {
            return None;
        }
        see(does, |seen| seen.scrolled(by, &does.room));
        Some(by.x - across)
    }
}

/// Stop at the main controls, with a further pull revealing the whole panel.
fn panel_stop(width: f32, room: f32) -> f32 {
    let open = 180_f32.min(room);
    if width < open * 0.5 {
        0.
    } else if width > (open + room) * 0.5 {
        room
    } else {
        open
    }
}

#[test]
fn finger_panel_stops_at_the_controls_or_either_edge() {
    assert_eq!(panel_stop(80., 402.), 0.);
    assert_eq!(panel_stop(210., 402.), 180.);
    assert_eq!(panel_stop(390., 402.), 402.);
    assert_eq!(panel_stop(280., 280.), 280.);
}

fn folder_hit(pages: &::theme::pages::Pages, name: &str, depth: u32, x: f64, y: f64) -> bool {
    let inset = f64::from(depth.min(6)) * 8.;
    (0.0..44.).contains(&y)
        && (inset..260.).contains(&x)
        && (x < inset + 44. || arrangement_canvas::over_name(pages, name, x - inset - 18., 0.))
}

#[test]
fn finger_folder_caption_includes_the_chevron_and_name_only_on_its_row() {
    let pages = ::theme::pages::Pages::fts();
    let hit = |x, y| folder_hit(&pages, "Percussion", 2, x, y);
    assert!(hit(18., 43.));
    assert!(hit(85., 10.));
    assert!(!hit(8., 10.));
    assert!(!hit(18., 44.));
    assert!(!hit(250., 10.));
}
