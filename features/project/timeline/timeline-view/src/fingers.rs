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
use timeline_view_model::fingers::{Fingers, Fling, REST_MS, Said, TWICE_MS, aim};
use timeline_view_model::tools::{SceneRef, Target};
use tool::{Button, Geometry, Held, Point};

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
    pub pointing: Pointing,
    /// The gesture under way dropped, nothing changed (Escape's).
    pub drop_it: Rc<dyn Fn()>,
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
    /// The menu of something, at a place in the lanes: as far across as the
    /// song is, as far down as the lanes' corner. None: no menu.
    pub offer: Callback<Option<(Target, Point)>>,
}

/// The fingers on one arrangement, kept from render to render.
#[derive(Clone, Default)]
pub(crate) struct Hand(Rc<Kept>);

#[derive(Default)]
struct Kept {
    fingers: RefCell<Fingers>,
    began: Cell<Option<web_time::Instant>>,
    does: RefCell<Option<Does>>,
    /// The flight or glide under way; another takes over with the next number.
    flight: Cell<u32>,
    flying: Cell<bool>,
    /// From the finger to the place it holds, pixels: an edge is held by the
    /// edge, wherever beside it the finger came down.
    beside: Cell<(f64, f64)>,
    /// The view before two taps brought an item near, and as they left it.
    near: Cell<Option<(Seen, Seen)>>,
    /// The tap that waits to be sure it's only one.
    waits: Cell<u32>,
    /// A finger has moved the view, and it hasn't come to rest yet.
    left: Cell<bool>,
    /// It was a finger that took the view away from the playhead.
    lost: Cell<bool>,
}

/// The fingers down now, in the window.
fn points(event: &TouchEvent) -> Vec<Point> {
    let touches = event.touches().into_iter().map(|finger| finger.client_coordinates());
    touches.map(|at| Point { x: at.x, y: at.y }).collect()
}

impl Hand {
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

    pub fn down(&self, event: &TouchEvent) {
        // Ours: no page under it scrolls, and no mouse is made of it.
        event.prevent_default();
        let (down, caught) = (points(event), self.halts());
        let holds = down.len() == 1 && down.first().is_some_and(|at| self.held(*at).is_some());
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
        let said = self.0.fingers.borrow_mut().up(event.touches().len(), self.now());
        self.act(said);
        if event.touches().is_empty() && !self.0.flying.get() {
            self.settles();
        }
    }

    pub fn cancelled(&self) {
        let said = self.0.fingers.borrow_mut().cancelled();
        self.act(said);
        self.settles();
    }

    /// Where a mouse would press for what's selected under `at`.
    fn held(&self, at: Point) -> Option<Point> {
        let does = self.doing()?;
        // Nothing selected, nothing to look for: the geometry isn't asked
        // (read at a new zoom, it's worked out again).
        if does.scene.borrow().timeline.presence.items.is_empty() {
            return None;
        }
        let (on, geometry) = ((does.lanes_at)(at.x, at.y)?, (does.geometry)()?);
        aim::held(&geometry, on).filter(|_| on.x >= 0.0 && on.y >= 0.0)
    }

    fn act(&self, said: Said) {
        let Some(does) = self.doing() else { return };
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
                self.0.left.set(self.0.left.get() || by.x != 0.0);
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
                self.0.left.set(true);
            }
            Said::Took(at) => self.take(&does, at),
            Said::Moved(at) => {
                (does.pointing.motion)(self.holding(at), Held::default(), true);
            }
            Said::LetGo(at) => {
                (does.pointing.release)(self.holding(at), Held::default());
            }
            Said::Dropped => (does.drop_it)(),
            Said::Rested(at) => rest(&does, at),
            Said::Tapped(at) => self.tap(&does, at),
            Said::TappedTwice(at) => {
                self.0.waits.set(self.0.waits.get().wrapping_add(1));
                self.bring_near(&does, at);
            }
        }
    }

    fn holding(&self, at: Point) -> (f64, f64) {
        let (x, y) = self.0.beside.get();
        (at.x + x, at.y + y)
    }

    /// What's under the finger pressed as a mouse would press it.
    fn take(&self, does: &Does, at: Point) {
        let beside = self.held(at).and_then(|place| {
            let on = (does.lanes_at)(at.x, at.y)?;
            Some((place.x - on.x, place.y - on.y))
        });
        self.0.beside.set(beside.unwrap_or_default());
        // The long press went on to a drag: what it offered isn't wanted.
        does.offer.call(None);
        (does.pointing.press)(self.holding(at), Held::default(), Button::Left);
    }

    fn tap(&self, does: &Does, at: Point) {
        let Some(on) = (does.lanes_at)(at.x, at.y) else { return };
        let Some(geometry) = (does.geometry)() else { return };
        // The track panel's buttons: pressed and let go.
        if on.x < 0.0 {
            let meant = aim::control(&geometry, on);
            let place = (at.x + meant.x - on.x, at.y + meant.y - on.y);
            (does.pointing.press)(place, Held::default(), Button::Left);
            (does.pointing.release)(place, Held::default());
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
                return (Seen { zoom: 1.0, rows: 1.0, across: 0.0, down: 0.0 }, true);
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
        let down = at.y - (does.corner)().1;
        does.offer.call(Some((target, Point { x: on.x, y: down })));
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
    (does.pointing.press)((at.x, at.y), Held::default(), Button::Right);
    (does.pointing.release)((at.x, at.y), Held::default());
}

/// The bands of the sections and the markers.
const MARKS: [&str; 2] = ["band:regions", "band:markers"];

/// How far across the lanes the playhead goes before the page turns, and
/// where it's put then.
const TURNS: f64 = 0.85;
const TURNED: f64 = 0.12;

/// The playhead kept in sight while the view follows it, a page at a time:
/// a leaf of its own, so a playhead moving renders nothing else.
#[component]
pub(crate) fn Following(
    position: ReadSignal<f32>,
    /// Whether the view follows (`timeline::View::follow`).
    follow: bool,
    hand: HandProp,
    move_view: Callback<TimelineAction>,
    scene: SceneProp,
) -> Element {
    let follow = use_memo(use_reactive!(|follow| follow));
    use_effect(move || {
        let at = f64::from(position());
        if !follow() || hand.0.0.left.get() || hand.0.0.flying.get() {
            return;
        }
        let (zoom, across, width) = {
            let scene = scene.0.borrow();
            (scene.timeline.view.zoom, scene.across, scene.lanes_px)
        };
        let x = at * zoom - across;
        if width > 0.0 && (x < 0.0 || x > width * TURNS) {
            move_view.call(TimelineAction::ScrollTo {
                at: (at - width * TURNED / zoom.max(f64::EPSILON)).max(0.0),
            });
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
