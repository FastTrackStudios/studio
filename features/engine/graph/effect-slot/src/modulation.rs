//! What swings an effect's parameters, summed at its slot: each route's
//! source, on every frame, added to what the parameter's lane plays there
//! ([`parameter_modulation::heard`]), before the effect is told.
//!
//! Playing, a wave is where the song is, so a seek and a render hear what
//! playing there does. Stopped, it goes on by the engine's own frames, so
//! an effect played live swings with nothing rolling.

use std::sync::atomic::{AtomicU32, Ordering};

use curve::{Cursor, Point};
use parameter_modulation::{Listen, MOST, Place, Route, Source, depth_from, depth_of, depth_to, heard};

use crate::BYPASS_LANE;

/// The lane that plays route `id`'s depth is `DEPTH_LANES + id`.
pub const DEPTH_LANES: u32 = u32::MAX - DEPTHS;
/// How many of those there are, up to the bypass lane.
const DEPTHS: u32 = 1 << 16;

/// The lane of the depth `key` addresses, if it does one's
/// ([`parameter_modulation::depth_key`]).
#[must_use]
pub fn depth_lane(key: &str) -> Option<u32> {
    depth_of(key).filter(|id| *id < DEPTHS).map(|id| DEPTH_LANES + id)
}

/// Whether lane `index` is a route's depth, not a parameter of the effect's.
pub(crate) const fn is_depth(index: u32) -> bool {
    index >= DEPTH_LANES && index != BYPASS_LANE
}

/// A route and the lane it swings: its parameter's place in the effect, or
/// another route's depth ([`depth_lane`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Routed {
    pub route: Route,
    pub lane: u32,
}

/// A route as it plays.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Swing {
    route: Route,
    /// Those that swing its depth, by their place in the list.
    feeds: Vec<usize>,
    /// Its depth's envelope (0 to 1), if it has one.
    depth: Vec<Point>,
    cursor: Cursor,
    /// A follower's: where it is, and how far it goes to what it hears in a
    /// frame, up and down.
    level: f64,
    rise: f64,
    fall: f64,
}

/// `routes` that are on, ready to play over `depths`, and for each the lane
/// it swings (none for one that swings a depth).
pub(crate) fn swings(routes: Vec<Routed>, mut depths: Vec<(u32, Vec<Point>)>) -> (Vec<Swing>, Vec<Option<u32>>) {
    let routes: Vec<Routed> = routes.into_iter().filter(|each| each.route.enabled).take(MOST).collect();
    let feeds = |id: u32| {
        let feeding = |(n, each): (usize, &Routed)| (each.lane == DEPTH_LANES.saturating_add(id)).then_some(n);
        routes.iter().enumerate().filter_map(feeding).collect::<Vec<_>>()
    };
    let lanes = routes.iter().map(|each| (!is_depth(each.lane)).then_some(each.lane)).collect();
    let swings = routes
        .iter()
        .map(|each| Swing {
            route: each.route.clone(),
            feeds: feeds(each.route.id),
            depth: depths
                .iter_mut()
                .find(|(lane, _)| *lane == DEPTH_LANES.saturating_add(each.route.id))
                .map(|(_, points)| std::mem::take(points))
                .unwrap_or_default(),
            cursor: Cursor::new(),
            level: 0.0,
            rise: 1.0,
            fall: 1.0,
        })
        .collect();
    (swings, lanes)
}

impl Swing {
    /// Ready at `rate` frames a second, in the place of `was`: a follower
    /// goes on from where that one had got to. No allocation.
    pub(crate) fn take_over(&mut self, was: &[Swing], rate: f64) {
        let Source::Follower { attack, release, .. } = self.route.source else {
            return;
        };
        let share = |seconds: f64| {
            if seconds * rate > 0.0 {
                1.0 - libm::exp(-1.0 / (seconds * rate))
            } else {
                1.0
            }
        };
        (self.rise, self.fall) = (share(attack), share(release));
        if let Some(was) = was.iter().find(|was| was.route.id == self.route.id) {
            self.level = was.level;
        }
    }
}

/// One frame: where its waves are, where its depths' envelopes are
/// (seconds), and how loud what its followers listen to is there.
pub(crate) struct Frame<P> {
    pub place: Place,
    pub at: f64,
    pub peak: P,
}

/// What swing `n` adds on `frame`, normalized. Each is asked once a frame
/// (a route swings one thing, and nothing swings itself), so a follower
/// moves on by one.
pub(crate) fn offset<P: Fn(Listen) -> f64>(swings: &mut [Swing], n: usize, frame: &Frame<P>) -> f64 {
    let mut moved = 0.0;
    for feed in 0..swings[n].feeds.len() {
        let feed = swings[n].feeds[feed];
        moved += offset(swings, feed, frame);
    }
    let swing = &mut swings[n];
    let source = match &swing.route.source {
        Source::Follower { of, .. } => {
            let now = (frame.peak)(*of).min(1.0);
            let share = if now > swing.level { swing.rise } else { swing.fall };
            swing.level += (now - swing.level) * share;
            swing.level
        }
        timed => timed.at(frame.place).unwrap_or(0.0),
    };
    let set = swing.cursor.value(&swing.depth, frame.at);
    let depth = match (set, swing.feeds.is_empty()) {
        (None, true) => swing.route.depth,
        (set, _) => depth_from(heard(set.unwrap_or_else(|| depth_to(swing.route.depth)), moved)),
    };
    swing.route.offset(source, depth)
}

/// Where a swung parameter is: what it is set or automated to, and the
/// least and the most it was heard at over the last block (all 0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    /// The parameter's place in the effect.
    pub place: u32,
    pub base: f32,
    pub low: f32,
    pub high: f32,
}

/// The rings of a slot's swung parameters, written by its audio side each
/// block and read by a window. A read across a write mixes two blocks'
/// numbers, which a picture doesn't show.
#[derive(Default)]
pub(crate) struct Rings {
    rings: [RingCell; MOST],
}

#[derive(Default)]
struct RingCell {
    /// The place, from 1; 0: none.
    place: AtomicU32,
    base: AtomicU32,
    low: AtomicU32,
    high: AtomicU32,
}

impl Rings {
    /// Say ring `n`. Real-time safe.
    pub(crate) fn say(&self, n: usize, ring: Option<Ring>) {
        let Some(cell) = self.rings.get(n) else { return };
        if let Some(ring) = ring {
            cell.base.store(ring.base.to_bits(), Ordering::Relaxed);
            cell.low.store(ring.low.to_bits(), Ordering::Relaxed);
            cell.high.store(ring.high.to_bits(), Ordering::Relaxed);
        }
        cell.place.store(ring.map_or(0, |ring| ring.place + 1), Ordering::Release);
    }

    /// None from ring `n` on.
    pub(crate) fn clear_from(&self, n: usize) {
        for n in n..MOST {
            self.say(n, None);
        }
    }

    pub(crate) fn read(&self) -> Vec<Ring> {
        self.rings
            .iter()
            .filter_map(|cell| {
                let of = |value: &AtomicU32| f32::from_bits(value.load(Ordering::Relaxed));
                Some(Ring {
                    place: cell.place.load(Ordering::Acquire).checked_sub(1)?,
                    base: of(&cell.base),
                    low: of(&cell.low),
                    high: of(&cell.high),
                })
            })
            .collect()
    }
}
