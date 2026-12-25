//! Where a moving head may point: the aim it's asked for turned into the
//! aim it's sent, a frame at a time ([`Mover::turn`]). Allocates nothing.
//!
//! **The rule, per head:**
//! 1. **The goal** is the aim asked for, inside its pan and tilt limits. In
//!    a keep-out zone it's the nearest aim (panning or tilting) that's clear
//!    of every zone: the head stops at the zone's edge.
//! 2. **The way there** is straight, at no more than its speed.
//! 3. **Dark** while any of this frame's way is in a zone or outside its
//!    limits (a goal on the far side of a zone, limits just set), and for as
//!    long as nowhere it can turn is clear, or it has no place in the room
//!    to tell from.
//! 4. **Where it is isn't known** when nothing was sent before (the engine
//!    just started): one with zones is dark for as long as it could take it
//!    to its goal from anywhere it can turn.
//!
//! A head nothing can darken ([`Darkens::Not`]) isn't sent through a zone: it
//! stays on its own side. One already in a zone goes out of it, lit, and the
//! reading counts it.
//!
//! So a lit head is always sent an aim that's inside its limits and clear of
//! its zones. The head itself lags behind what it's sent: that's what the
//! speed (at or below its own) and a zone's margin are for.
//!
//! **The beam** is the one the encoder and the stage have: `mount * RotZ(pan)
//! * RotX(tilt) * -Z` (`light_patch::focus`), from where the fixture hangs.
//! A zone's margin makes it a cone: the zone is clear when no part of the box
//! is within `margin` degrees of the beam.

use fixture::ChanId;
use light_safety::{KeepOut, MovementLimit, PAN_REACH_DEG, TILT_REACH_DEG, Turn};
use patch::{Placement, Quat, Vec3};

/// How far past a zone's margin a stopped head stays, degrees, so that
/// rounding, and following the edge round a corner, don't put it back in.
const CLEAR_BY_DEG: f64 = 1.0;
/// How far apart the aims looked at are, along the way and beside a zone.
const LOOK_EVERY_DEG: f32 = 1.0;

/// How many frames back a head's aims are remembered: more than a player can
/// have worked out and not yet shown.
pub const REMEMBERED: usize = 32;

/// What takes a head's light away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Darkens {
    /// Its level: a dimmer, or emitters the encoder scales.
    #[default]
    ByLevel,
    /// Its shutter, known to be closed at 0.
    ByShutter,
    /// Nothing that's known.
    Not,
}

/// A moving head as the patch has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    /// Where it hangs, if the patch says.
    pub placement: Option<Placement>,
    /// How far the aim on the wire can be from the one sent, degrees: half a
    /// step of pan and of tilt on a head with no fine channels.
    pub rounding_deg: f64,
    pub darkens: Darkens,
}

/// Pan and tilt, degrees.
pub type Aim = (f32, f32);

/// A keep-out zone: its corners in order, its margin in radians.
#[derive(Debug, Clone)]
struct Zone {
    min: Vec3,
    max: Vec3,
    margin: f64,
}

/// One moving head: where it was last sent, and the limits it's held to. One
/// with none is only followed, so a limit set as it plays knows where the
/// head comes from.
#[derive(Debug, Clone)]
pub(crate) struct Mover {
    pub(crate) chan: ChanId,
    head: Head,
    /// A limit names it.
    pub(crate) limited: bool,
    pan: Turn,
    tilt: Turn,
    speed: Option<f32>,
    zones: Vec<Zone>,
    /// The aim last sent.
    pub(crate) sent: Option<Aim>,
    /// How long it may still be on its way from nobody knows where, seconds.
    pub(crate) unsure: f32,
    /// It's where it's first asked to be (a test's).
    #[cfg(test)]
    pub(crate) known: bool,
    /// The aims last sent, a ring: the next goes at `next`.
    past: [Option<Aim>; REMEMBERED],
    next: usize,
    /// Still on its way to its goal.
    pub(crate) moving: bool,
}

/// Where a head is sent this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turned {
    pub(crate) aim: Aim,
    pub(crate) dark: bool,
    /// The aim asked for isn't one it may have.
    pub(crate) stopped: bool,
    /// It should be dark, and nothing can make it so.
    pub(crate) lit: bool,
}

impl Mover {
    pub(crate) fn new(chan: ChanId, head: Head) -> Mover {
        // Hung nowhere anyone can tell is no place: kept out of every zone.
        let head = Head {
            placement: head.placement.and_then(somewhere),
            ..head
        };
        let whole = |reach: f32| Turn {
            from_deg: -reach,
            to_deg: reach,
        };
        Mover {
            chan,
            head,
            limited: false,
            pan: whole(PAN_REACH_DEG),
            tilt: whole(TILT_REACH_DEG),
            speed: None,
            zones: Vec::new(),
            sent: None,
            unsure: 0.0,
            #[cfg(test)]
            known: false,
            past: [None; REMEMBERED],
            next: 0,
            moving: false,
        }
    }

    /// Hold it to `limit` too.
    pub(crate) fn hold_to(&mut self, limit: &MovementLimit) {
        let both = |a: Turn, b: Option<Turn>| {
            b.map_or(a, |b| Turn {
                from_deg: a.from_deg.max(b.from_deg),
                to_deg: a.to_deg.min(b.to_deg),
            })
        };
        self.limited = true;
        self.pan = both(self.pan, limit.pan);
        self.tilt = both(self.tilt, limit.tilt);
        self.speed = match (self.speed, limit.max_deg_per_second) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let rounding = self.head.rounding_deg;
        self.zones.extend(limit.keep_out.iter().map(
            |KeepOut {
                 name: _,
                 from,
                 to,
                 margin_deg,
             }| Zone {
                min: Vec3 {
                    x: from.x.min(to.x),
                    y: from.y.min(to.y),
                    z: from.z.min(to.z),
                },
                max: Vec3 {
                    x: from.x.max(to.x),
                    y: from.y.max(to.y),
                    z: from.z.max(to.z),
                },
                margin: (f64::from(*margin_deg) + rounding).to_radians(),
            },
        ));
    }

    /// Go on from where `older` was sent.
    pub(crate) fn carry_from(&mut self, older: &Mover) {
        (self.sent, self.unsure, self.past, self.next) = (older.sent, older.unsure, older.past, older.next);
    }

    /// Go on from where it was sent `ago` frames before the last, if it's
    /// remembered.
    pub(crate) fn back_to(&mut self, ago: usize) {
        if ago < REMEMBERED {
            self.sent = self.past[(self.next + REMEMBERED - 1 - ago) % REMEMBERED].or(self.sent);
        }
    }

    pub(crate) fn darkens(&self) -> Darkens {
        self.head.darkens
    }

    /// The next frame, `seconds` after the last: where it's sent when it's
    /// asked for `asked`. `held`: the wire holds a stop's frame, so it's sent
    /// nowhere new.
    pub(crate) fn turn(&mut self, asked: Aim, seconds: f32, held: bool) -> Turned {
        let turned = self.turned(self.the_short_way(asked), seconds, held);
        self.past[self.next] = Some(on_the_wire(turned.aim));
        self.next = (self.next + 1) % REMEMBERED;
        turned
    }

    /// `asked`, by the whole turn nearest to where it was sent: an aim solved
    /// from a place is within half a turn of straight, so one that crosses
    /// behind the head would send it all the way round, lit.
    fn the_short_way(&self, asked: Aim) -> Aim {
        let Some((was, _)) = self.sent else { return asked };
        let mut pan = asked.0;
        for other in [asked.0 - 360.0, asked.0 + 360.0] {
            let there = (self.pan.from_deg..=self.pan.to_deg).contains(&other);
            if there && (other - was).abs() < (pan - was).abs() {
                pan = other;
            }
        }
        (pan, asked.1)
    }

    fn turned(&mut self, asked: Aim, seconds: f32, held: bool) -> Turned {
        if !self.limited {
            // Held, it's still where the stop left it, for a limit set now.
            if !held || self.sent.is_none() {
                self.sent = Some(on_the_wire(asked));
            }
            return Turned {
                aim: asked,
                dark: false,
                stopped: false,
                lit: false,
            };
        }
        if let Some(aim) = self.sent.filter(|_| held) {
            self.moving = false;
            return self.shown(aim, !(self.within(aim) && self.clear(aim, 0.0)), false);
        }
        let Some(goal) = self.goal(asked) else {
            // Nowhere is clear: it stays where it is, dark.
            self.moving = false;
            let aim = *self.sent.get_or_insert(on_the_wire(asked));
            return self.shown(aim, true, true);
        };
        if self.sent.is_none() && !self.zones.is_empty() {
            let furthest = |goal: f32, reach: f32| goal.abs() + reach;
            let far = furthest(goal.0, PAN_REACH_DEG).max(furthest(goal.1, TILT_REACH_DEG));
            self.unsure = self.speed.map_or(0.0, |speed| far / speed.max(1.0));
            #[cfg(test)]
            if self.known {
                self.unsure = 0.0;
            }
        }
        let from = self.sent.unwrap_or(goal);
        let aim = match self.speed {
            Some(speed) => toward(from, goal, speed * seconds.max(0.0)),
            None => goal,
        };
        // Without a speed it isn't followed on its way (and has no zones).
        let from = if self.speed.is_some() { from } else { aim };
        let dark = !self.clear_between(from, aim);
        if dark && self.head.darkens == Darkens::Not && self.within(from) && self.clear(from, 0.0) {
            // It would cross a zone lit: it stays on this side.
            self.moving = false;
            self.sent = Some(from);
            return self.shown(from, false, true);
        }
        self.sent = Some(aim);
        let unsure = self.unsure > 0.0;
        self.unsure = (self.unsure - seconds.max(0.0)).max(0.0);
        self.moving = aim != goal || unsure;
        self.shown(aim, dark || unsure, goal != asked)
    }

    /// Sent `aim`, `dark` if it can be.
    fn shown(&self, aim: Aim, dark: bool, stopped: bool) -> Turned {
        let can = self.head.darkens != Darkens::Not;
        Turned {
            aim,
            dark: dark && can,
            stopped,
            lit: dark && !can,
        }
    }

    /// The nearest aim to `asked` it may have, lit; `None` when there's none.
    fn goal(&self, asked: Aim) -> Option<Aim> {
        let (pan, tilt) = (self.pan, self.tilt);
        if pan.from_deg > pan.to_deg || tilt.from_deg > tilt.to_deg {
            return None; // Two limits with nothing in common.
        }
        let finite = |deg: f32| if deg.is_finite() { deg } else { 0.0 };
        let asked = (
            finite(asked.0).clamp(pan.from_deg, pan.to_deg),
            finite(asked.1).clamp(tilt.from_deg, tilt.to_deg),
        );
        if self.clear(asked, 0.0) {
            return Some(asked);
        }
        self.head.placement.as_ref()?;
        // Outwards a step at a time, panning and tilting each way: the first
        // clear aim, then back to where it became clear.
        let steps: [Aim; 4] = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        let mut by = LOOK_EVERY_DEG;
        while by <= 2.0 * PAN_REACH_DEG {
            for step in steps {
                let away = |by: f32| (step.0 * by + asked.0, step.1 * by + asked.1);
                if !self.within(away(by)) || !self.clear(away(by), CLEAR_BY_DEG) {
                    continue;
                }
                let (mut inside, mut outside) = (by - LOOK_EVERY_DEG, by);
                for _ in 0..8 {
                    let middle = f32::midpoint(inside, outside);
                    if self.clear(away(middle), CLEAR_BY_DEG) {
                        outside = middle;
                    } else {
                        inside = middle;
                    }
                }
                return Some(away(outside));
            }
            by += LOOK_EVERY_DEG;
        }
        None
    }

    fn within(&self, (pan, tilt): Aim) -> bool {
        (self.pan.from_deg..=self.pan.to_deg).contains(&pan) && (self.tilt.from_deg..=self.tilt.to_deg).contains(&tilt)
    }

    /// Whether `aim` is clear of every zone by its margin and `more` degrees.
    fn clear(&self, aim: Aim, more: f64) -> bool {
        if self.zones.is_empty() {
            return true;
        }
        let Some(hang) = &self.head.placement else { return false };
        let beam = beam(hang.orientation, aim);
        self.zones
            .iter()
            .all(|zone| !zone.lit_by(hang.position, beam, zone.margin + more.to_radians()))
    }

    /// Whether every aim from `from` to `to` is one it may have, lit.
    fn clear_between(&self, from: Aim, to: Aim) -> bool {
        let far = (to.0 - from.0).abs().max((to.1 - from.1).abs());
        let mut at = 0.0;
        while at < far {
            let aim = toward(from, to, at);
            if !self.within(aim) || !self.clear(aim, 0.0) {
                return false;
            }
            at += LOOK_EVERY_DEG;
        }
        self.within(to) && self.clear(to, 0.0)
    }
}

/// `aim` as far as a head turns: what the encoder puts on the wire.
fn on_the_wire((pan, tilt): Aim) -> Aim {
    let turn = |deg: f32, reach: f32| if deg.is_nan() { 0.0 } else { deg.clamp(-reach, reach) };
    (turn(pan, PAN_REACH_DEG), turn(tilt, TILT_REACH_DEG))
}

/// `hang` if it's a place, its turn made a rotation (a unit quaternion).
fn somewhere(hang: Placement) -> Option<Placement> {
    let Placement {
        position: at,
        orientation: Quat { w, x, y, z },
    } = hang;
    let long = (w * w + x * x + y * y + z * z).sqrt();
    let placed = at.x.is_finite() && at.y.is_finite() && at.z.is_finite() && long.is_finite() && long > 1e-6;
    placed.then(|| Placement {
        position: at,
        orientation: Quat {
            w: w / long,
            x: x / long,
            y: y / long,
            z: z / long,
        },
    })
}

/// From `from` straight toward `to`, `by` degrees of whichever of pan and
/// tilt has further to go; `to` itself once that's as near.
fn toward(from: Aim, to: Aim, by: f32) -> Aim {
    let (pan, tilt) = (to.0 - from.0, to.1 - from.1);
    let far = pan.abs().max(tilt.abs());
    if far <= by {
        return to;
    }
    let share = by / far;
    (pan.mul_add(share, from.0), tilt.mul_add(share, from.1))
}

/// Which way the beam of a head hung as `mount` goes, a unit vector, at a pan
/// and tilt in degrees.
#[must_use]
pub fn beam(mount: Quat, (pan, tilt): Aim) -> Vec3 {
    let (sin_pan, cos_pan) = f64::from(pan).to_radians().sin_cos();
    let (sin_tilt, cos_tilt) = f64::from(tilt).to_radians().sin_cos();
    let (x, y, z) = (-sin_pan * sin_tilt, cos_pan * sin_tilt, -cos_tilt);
    // `mount` turning (x, y, z): v + 2w(q × v) + 2q × (q × v).
    let Quat { w, x: qx, y: qy, z: qz } = mount;
    let cross = |(ax, ay, az): (f64, f64, f64), (bx, by, bz): (f64, f64, f64)| (ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx);
    let q = (qx, qy, qz);
    let once = cross(q, (x, y, z));
    let twice = cross(q, once);
    Vec3 {
        x: x + 2.0 * (w * once.0 + twice.0),
        y: y + 2.0 * (w * once.1 + twice.1),
        z: z + 2.0 * (w * once.2 + twice.2),
    }
}

fn length(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

impl Zone {
    /// Whether a beam from `at` along `beam`, `angle` radians wide each side,
    /// touches the box.
    ///
    /// The cone is every ball centred `t` along the beam with radius `t sin
    /// angle`, so it touches when, for some `t`, the box is that near: the
    /// least of `distance(t) - t sin angle`, which is convex, isn't above 0.
    fn lit_by(&self, at: Vec3, beam: Vec3, angle: f64) -> bool {
        let Zone { min, max, .. } = self;
        let half = length(max.x - min.x, max.y - min.y, max.z - min.z) / 2.0;
        let to = Vec3 {
            x: f64::midpoint(min.x, max.x) - at.x,
            y: f64::midpoint(min.y, max.y) - at.y,
            z: f64::midpoint(min.z, max.z) - at.z,
        };
        let away = length(to.x, to.y, to.z);
        // Too far to reckon with: not known to be clear.
        let reach = away + half;
        if reach.is_nan() || reach > TOO_FAR {
            return true;
        }
        // Quickly no: outside the ball round the box, and it's not that way.
        if away > half {
            let off = ((to.x * beam.x + to.y * beam.y + to.z * beam.z) / away).clamp(-1.0, 1.0).acos();
            if off > (half / away).asin() + angle {
                return false;
            }
        }
        let (sin, cos) = angle.sin_cos();
        let above = |t: f64| {
            let outside = |at: f64, along: f64, min: f64, max: f64| {
                let p = t.mul_add(along, at);
                (min - p).max(p - max).max(0.0)
            };
            length(
                outside(at.x, beam.x, min.x, max.x),
                outside(at.y, beam.y, min.y, max.y),
                outside(at.z, beam.z, min.z, max.z),
            ) - t * sin
        };
        // Past the far side of the box a wider ball is only further away.
        let (mut near, mut far) = (0.0, (away + half) / cos.max(0.1));
        for _ in 0..64 {
            let (a, b) = (near + (far - near) / 3.0, far - (far - near) / 3.0);
            let (above_a, above_b) = (above(a), above(b));
            if above_a.min(above_b) <= TOUCHING {
                return true;
            }
            if above_a <= above_b { far = b } else { near = a }
        }
        false
    }
}

/// Past this the reckoning overflows, metres.
const TOO_FAR: f64 = 1e100;

/// A beam this near a box touches it, metres.
const TOUCHING: f64 = 1e-6;
