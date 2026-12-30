//! The lanes as they're seen while fingers move them: scrolled, zoomed
//! about the fingers, brought to an item and back. Plain numbers in and
//! out; the view is moved by the [`TimelineAction`]s of the difference.

use timeline::TimelineAction;
use tool::{Point, Rect};

/// The furthest in a finger zooms the time, pixels a second.
const NEAREST: f64 = 4000.0;
/// How much of the lanes' width and height an item brought near takes.
const FRAMED: (f64, f64) = (0.88, 0.5);

/// The lanes' zoom (pixels a second), the rows' zoom, and how far they're
/// scrolled, pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub zoom: f64,
    pub rows: f64,
    pub across: f64,
    pub down: f64,
}

/// What there is to see and the room to see it in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// The lanes' box, pixels. No width: only the tracks are seen, and
    /// the time stays put while the rows scroll and zoom.
    pub width: f64,
    pub height: f64,
    /// Where the song ends, seconds.
    pub end: f64,
    /// All the rows together at a rows' zoom of 1, pixels.
    pub tall: f64,
    /// The least and the most the rows zoom.
    pub rows: (f64, f64),
}

impl Room {
    /// The zoom that shows the whole song.
    #[must_use]
    pub fn whole(&self) -> f64 {
        (self.width / (self.end.max(1.0) * 1.04)).clamp(timeline::MIN_ZOOM, NEAREST)
    }

    /// Whether there are lanes, and not the tracks alone.
    #[must_use]
    pub fn has_lanes(&self) -> bool {
        self.width > 0.0
    }

    /// `seen` where there's something to see: nothing before the start or
    /// over the first track, half a page after the end, the last row down.
    fn keep(&self, seen: Seen) -> Seen {
        let across = (self.end * seen.zoom - self.width / 2.0).max(0.0);
        let down = (self.tall * seen.rows - self.height).max(0.0);
        Seen {
            across: seen.across.clamp(0.0, across),
            down: seen.down.clamp(0.0, down),
            ..seen
        }
    }

    fn zoomed(&self, zoom: f64) -> f64 {
        zoom.clamp(self.whole(), NEAREST)
    }

    fn tallened(&self, rows: f64) -> f64 {
        rows.clamp(self.rows.0, self.rows.1.max(self.rows.0))
    }
}

impl Seen {
    /// What's drawn moved `by`, as far as there's room.
    #[must_use]
    pub fn scrolled(self, by: Point, room: &Room) -> Seen {
        // Already further than a finger goes (a wheel took it there): a
        // finger brings it back, and never pushes it on.
        let kept = room.keep(Seen {
            across: self.across - by.x,
            down: self.down - by.y,
            ..self
        });
        Seen {
            across: if by.x == 0.0 || !room.has_lanes() {
                self.across
            } else {
                kept.across
            },
            down: if by.y == 0.0 { self.down } else { kept.down },
            ..self
        }
    }

    /// Zoomed `by` (the time, the rows) with what was under `from` under
    /// `to`: both from the lanes' corner, pixels. With the tracks alone two
    /// fingers move and resize only the rows.
    #[must_use]
    pub fn pinched(self, by: (f64, f64), (from, to): (Point, Point), room: &Room) -> Seen {
        if !room.has_lanes() {
            let rows = if by.1 == 1. { self.rows } else { room.tallened(self.rows * by.1) };
            return Seen {
                rows,
                down: ((self.down + from.y) * rows / self.rows - to.y).clamp(0.0, (room.tall * rows - room.height).max(0.0)),
                ..self
            };
        }
        let zoom = if by.0 == 1.0 { self.zoom } else { room.zoomed(self.zoom * by.0) };
        let rows = if by.1 == 1.0 { self.rows } else { room.tallened(self.rows * by.1) };
        room.keep(Seen {
            zoom,
            rows,
            across: (self.across + from.x) * zoom / self.zoom - to.x,
            down: (self.down + from.y) * rows / self.rows - to.y,
        })
    }

    /// Brought near to `item` (its box in the lanes, as seen now): as wide
    /// as the lanes nearly, its row half their height, in the middle.
    #[must_use]
    pub fn framing(self, item: Rect, room: &Room) -> Seen {
        if !room.has_lanes() {
            return self;
        }
        let zoom = room.zoomed(self.zoom * room.width * FRAMED.0 / item.w.max(1.0));
        let taller = (room.height * FRAMED.1 / item.h.max(1.0)).max(1.0);
        let rows = room.tallened(self.rows * taller).max(self.rows);
        let (wider, taller) = (zoom / self.zoom, rows / self.rows);
        room.keep(Seen {
            zoom,
            rows,
            across: item.x * wider - (room.width - item.w * wider) / 2.0,
            down: item.y * taller - (room.height - item.h * taller) / 2.0,
        })
    }

    /// The whole song, its rows as they are.
    #[must_use]
    pub fn whole(self, room: &Room) -> Seen {
        if !room.has_lanes() {
            return self;
        }
        Seen {
            zoom: room.whole(),
            across: 0.0,
            ..self
        }
    }

    /// `part` (0 to 1) of the way to `to`. One place stays where it is on
    /// the way, so it goes straight in rather than round.
    #[must_use]
    pub fn towards(self, to: Seen, part: f64) -> Seen {
        let (zoom, across) = between((self.zoom, self.across), (to.zoom, to.across), part);
        let (rows, down) = between((self.rows, self.down), (to.rows, to.down), part);
        Seen { zoom, rows, across, down }
    }

    /// The view's own actions from `was` to this: only what changed, a zoom
    /// before the scroll that's told in it.
    #[must_use]
    pub fn since(self, was: Seen) -> Vec<TimelineAction> {
        let mut actions = Vec::new();
        if self.zoom != was.zoom {
            actions.push(TimelineAction::SetZoom { zoom: self.zoom });
        }
        if self.zoom != was.zoom || self.across != was.across {
            actions.push(TimelineAction::ScrollTo {
                at: self.across / self.zoom.max(f64::EPSILON),
            });
        }
        if self.rows != was.rows {
            actions.push(TimelineAction::SetRows { rows: self.rows });
        }
        if self.rows != was.rows || self.down != was.down {
            actions.push(TimelineAction::ScrollTracks { top: self.down });
        }
        actions
    }

    /// Whether this is `other` to the eye.
    #[must_use]
    pub fn is_near(self, other: Seen) -> bool {
        let like = |a: f64, b: f64| (a / b.max(f64::EPSILON) - 1.0).abs() < 0.01;
        like(self.zoom, other.zoom)
            && like(self.rows, other.rows)
            && (self.across - other.across).abs() < 4.0
            && (self.down - other.down).abs() < 4.0
    }
}

/// A scale and its scroll `part` of the way: the scale by equal steps to
/// the eye, the scroll with the scale, so what doesn't move stays still.
fn between((scale, scroll): (f64, f64), (to_scale, to_scroll): (f64, f64), part: f64) -> (f64, f64) {
    let part = part.clamp(0.0, 1.0);
    if part >= 1.0 {
        return (to_scale, to_scroll);
    }
    let now = scale * (to_scale / scale.max(f64::EPSILON)).powf(part);
    let grown = to_scale - scale;
    let along = if grown.abs() < scale * 1e-6 { part } else { (now - scale) / grown };
    (now, scroll + (to_scroll - scroll) * along)
}

/// How far a move of `ms` is along `over` ms, 0 to 1: quick away, gently in.
#[must_use]
pub fn eased(ms: f64, over: f64) -> f64 {
    let left = 1.0 - (ms / over.max(1.0)).clamp(0.0, 1.0);
    1.0 - left * left * left
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        width: 292.0,
        height: 500.0,
        end: 240.0,
        tall: 2_000.0,
        rows: (0.3, 6.0),
    };
    const SEEN: Seen = Seen {
        zoom: 20.0,
        rows: 1.0,
        across: 1_000.0,
        down: 400.0,
    };

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn a_scroll_goes_with_the_finger_and_ends_where_the_song_does() {
        let on = SEEN.scrolled(p(-30.0, -20.0), &ROOM);
        assert_eq!((on.across, on.down), (1_030.0, 420.0));
        let back = SEEN.scrolled(p(5_000.0, 5_000.0), &ROOM);
        assert_eq!((back.across, back.down), (0.0, 0.0));
        let end = SEEN.scrolled(p(-90_000.0, -90_000.0), &ROOM);
        assert_eq!((end.across, end.down), (240.0 * 20.0 - 146.0, 1_500.0));
    }

    #[test]
    fn a_pinch_keeps_what_is_under_the_fingers_under_them() {
        let at = p(100.0, 200.0);
        let seconds = |seen: Seen, x: f64| (seen.across + x) / seen.zoom;
        let wider = SEEN.pinched((1.5, 1.0), (at, at), &ROOM);
        assert_eq!((wider.zoom, wider.rows, wider.down), (30.0, 1.0, 400.0));
        assert!((seconds(wider, 100.0) - seconds(SEEN, 100.0)).abs() < 1e-9);
        let taller = SEEN.pinched((1.0, 2.0), (at, p(100.0, 230.0)), &ROOM);
        assert_eq!((taller.zoom, taller.rows, taller.across), (20.0, 2.0, 1_000.0));
        assert!(((taller.down + 230.0) / 2.0 - (400.0 + 200.0)).abs() < 1e-9);
    }

    #[test]
    fn a_pinch_goes_from_the_whole_song_to_a_wave_and_no_further() {
        let at = p(100.0, 200.0);
        let out = SEEN.pinched((0.0001, 1.0), (at, at), &ROOM);
        assert_eq!((out.zoom, out.across), (ROOM.whole(), 0.0));
        assert!(240.0 * out.zoom <= ROOM.width, "all of it is in sight");
        assert_eq!(SEEN.pinched((1e9, 1.0), (at, at), &ROOM).zoom, NEAREST);
    }

    #[test]
    fn an_item_brought_near_is_whole_and_in_the_middle_and_the_way_back_is_where_it_was() {
        let item = Rect {
            x: 1_060.0,
            y: 450.0,
            w: 80.0,
            h: 56.0,
        };
        let near = SEEN.framing(item, &ROOM);
        let (wider, taller) = (near.zoom / SEEN.zoom, near.rows / SEEN.rows);
        let left = item.x * wider - near.across;
        let right = left + item.w * wider;
        assert!(
            left > 0.0 && right < ROOM.width && right - left > ROOM.width * 0.8,
            "{left} to {right}"
        );
        let top = item.y * taller - near.down;
        assert!(top > 0.0 && top + item.h * taller < ROOM.height, "{top}");
        assert_eq!(near.towards(SEEN, 1.0), SEEN);
    }

    #[test]
    fn on_the_way_one_place_stays_where_it_is() {
        let to = SEEN.pinched((4.0, 1.0), (p(150.0, 0.0), p(150.0, 0.0)), &ROOM);
        let second = (SEEN.across + 150.0) / SEEN.zoom;
        for part in [0.1, 0.4, 0.8] {
            let seen = SEEN.towards(to, part);
            assert!((second * seen.zoom - seen.across - 150.0).abs() < 1e-6, "{part}: {seen:?}");
        }
    }

    #[test]
    fn with_the_tracks_alone_only_the_rows_scroll_and_zoom() {
        let tracks = Room { width: 0.0, ..ROOM };
        let on = SEEN.scrolled(p(-30.0, -20.0), &tracks);
        assert_eq!(on, Seen { down: 420.0, ..SEEN });
        let at = |y: f64| p(100.0, y);
        assert_eq!(SEEN.pinched((2.0, 1.0), (at(200.0), at(200.0)), &tracks), SEEN);
        assert_eq!(
            SEEN.pinched((1.0, 2.0), (at(200.0), at(170.0)), &tracks),
            Seen {
                down: 1030.0,
                rows: SEEN.rows * 2.0,
                ..SEEN
            }
        );
        assert_eq!(SEEN.whole(&tracks), SEEN);
        let item = Rect {
            x: 0.0,
            y: 0.0,
            w: 80.0,
            h: 56.0,
        };
        assert_eq!(SEEN.framing(item, &tracks), SEEN);
    }

    #[test]
    fn only_what_moved_is_said() {
        assert!(SEEN.since(SEEN).is_empty());
        let on = SEEN.scrolled(p(-20.0, 0.0), &ROOM);
        assert_eq!(on.since(SEEN), [TimelineAction::ScrollTo { at: 51.0 }]);
        let wider = SEEN.pinched((2.0, 1.0), (p(0.0, 0.0), p(0.0, 0.0)), &ROOM);
        assert_eq!(
            wider.since(SEEN),
            [TimelineAction::SetZoom { zoom: 40.0 }, TimelineAction::ScrollTo { at: 50.0 }]
        );
    }
}
