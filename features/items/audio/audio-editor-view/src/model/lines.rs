//! An item's line: its volume, pan, mute or pitch envelope, or, on a volume
//! with no points, its gain. Shaped with the gestures every automation lane
//! has ([`automation_lane::gesture`]).
//!
//! An envelope counts from where its item starts, in seconds of the song or
//! in beats: the item's rate and how far into its recording it starts move
//! no point. [`Clock`] is the one place that's said.

use std::collections::HashMap;

use audio_editor::{Camera, Line};
use audio_editor_canvas::{Ridden, line_height};
use audio_item::{AudioItem, AudioItemAction, MAX_GAIN};
use automation::{Automation, AutomationAction, Envelope, EnvelopeId, EnvelopeTime, PointId, PointSet, Target};
use automation_lane::{Scale, gesture};
use curve::Point;
use item::{Item, ItemAction, ItemId, Items};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

/// How near its line a press takes hold of it, pixels.
pub const NEAR: f64 = 7.0;
/// How far from the path drawn the points kept of it may be: dB on a gain.
const THINNED: f64 = 0.25;

#[must_use]
pub fn target(line: Line, item: ItemId) -> Target {
    match line {
        Line::Volume => Target::ItemVolume(item),
        Line::Pan => Target::ItemPan(item),
        Line::Mute => Target::ItemMute(item),
        Line::Pitch => Target::ItemPitch(item),
    }
}

/// How `line`'s values step: a mute is on or off.
const fn steps(line: Line) -> Option<u32> {
    match line {
        Line::Mute => Some(2),
        Line::Volume | Line::Pan | Line::Pitch => None,
    }
}

/// The time of one item's envelope and of the song.
#[derive(Clone, Copy)]
pub struct Clock<'a> {
    from: f64,
    tempo: &'a TempoMap,
    beats: bool,
}

impl<'a> Clock<'a> {
    #[must_use]
    pub fn of(item: &Item, envelope: &Envelope, tempo: &'a TempoMap) -> Clock<'a> {
        Clock {
            from: item.position,
            tempo,
            beats: envelope.time == EnvelopeTime::Beats,
        }
    }

    /// `at` seconds of the song, as the envelope counts.
    #[must_use]
    pub fn own(&self, at: f64) -> f64 {
        let into = at - self.from;
        if self.beats { self.tempo.beats_at(Seconds(into)).0 } else { into }
    }

    /// The other way.
    #[must_use]
    pub fn song(&self, own: f64) -> f64 {
        self.from + if self.beats { self.tempo.seconds_at(Beats(own)).0 } else { own }
    }
}

/// The envelope `line` is of `item`; one of its own to begin with, not in
/// the song yet, where it has none.
#[must_use]
pub fn envelope(automation: &Automation, line: Line, item: ItemId) -> (Envelope, bool) {
    let target = target(line, item);
    if let Some(own) = automation.on(&target.address()) {
        return (own.clone(), false);
    }
    let last = automation.envelopes().iter().map(|envelope| envelope.id.0).max().unwrap_or(0);
    (Envelope::new(EnvelopeId(last + 1), target), true)
}

/// `action` on `envelope`: put in the song with it, when it isn't there yet.
fn made(envelope: &Envelope, new: bool, action: AutomationAction) -> AutomationAction {
    let points = match (&action, new) {
        (AutomationAction::AddPoint { point, .. }, true) => vec![*point],
        (AutomationAction::WritePoints { points, .. }, true) => points.clone(),
        _ => return action,
    };
    AutomationAction::AddEnvelope {
        envelope: Envelope {
            points,
            ..envelope.clone()
        },
    }
}

/// What a press on an item's line took hold of.
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    /// A point, and those picked with it.
    Point(PointId),
    /// The curve between two: a new point there.
    New,
    /// The gain, on every item edited with it.
    Gain,
    /// A band round points.
    Band,
    /// The path drawn: seconds of the song, and heights.
    Path(Vec<(f64, f64)>),
}

/// An item's line held at `at`: when, and how far up the lane.
#[derive(Debug, Clone, PartialEq)]
pub struct Grab {
    pub item: ItemId,
    pub at: (f64, f64),
    pub does: Does,
}

/// What a press or a drag of a line comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Comes {
    Ride(AutomationAction),
    Gain(Vec<ItemAction>),
    Pick(Option<PointSet>),
    Nothing,
}

/// The song as an item's line reads it.
#[derive(Clone, Copy)]
pub struct Song<'a> {
    pub items: &'a Items,
    pub automation: &'a Automation,
    pub tempo: &'a TempoMap,
}

/// How tall the line drawn is at `at`, 0 to 1: the curve, or the gain.
fn height_at(song: Song, line: Line, item: &Item, at: f64) -> f64 {
    let (own, new) = envelope(song.automation, line, item.id);
    let scale = Scale::of(&own.target);
    let value = own.value_at(Clock::of(item, &own, song.tempo).own(at));
    scale.height(match value {
        Some(value) => value,
        None if line == Line::Volume && (new || own.points.is_empty()) => gain(item),
        None => automation::neutral(&own.target),
    })
}

fn gain(item: &Item) -> f64 {
    AudioItem::from_data(&item.data).map_or(1.0, |audio| audio.gain)
}

/// Whether `item`'s volume is its gain alone, so its line is that.
fn is_its_gain(song: Song, line: Line, item: ItemId) -> bool {
    line == Line::Volume && envelope(song.automation, line, item).0.points.is_empty()
}

/// How a press at `at` (when, how far up a lane `tall` pixels) takes hold of
/// `item`'s line, or what it does at once: a point with Alt is taken away, a
/// double-click puts a point or the gain back, or adds a point.
#[must_use]
pub fn pressed(song: Song, line: Line, item: &Item, at: (f64, f64), camera: &Camera, held: tool::Held, clicks: u8) -> Result<Grab, Comes> {
    let (own, new) = envelope(song.automation, line, item.id);
    let clock = Clock::of(item, &own, song.tempo);
    let (time, height) = (clock.own(at.0), at.1);
    let view = gesture::View {
        per_pixel: (clock.own(at.0 + 1.0 / camera.zoom) - time).abs().max(1e-12),
        height: camera.lane,
        grid: None,
    };
    let grab = |does| Ok(Grab { item: item.id, at, does });
    if let Some(point) = gesture::point_at(&own, &view, time, height) {
        if held.alt {
            return Err(gesture::delete(&own, point).map_or(Comes::Nothing, Comes::Ride));
        }
        if clicks > 1 {
            let was = own.points[own.index_of(point).unwrap_or_default()];
            let to = Point {
                value: automation::neutral(&own.target),
                ..was
            };
            return Err(if to == was {
                Comes::Nothing
            } else {
                Comes::Ride(AutomationAction::MovePoint { id: own.id, point, to })
            });
        }
        return grab(Does::Point(point));
    }
    let on_it = (height_at(song, line, item, at.0) - height).abs() * camera.lane <= NEAR;
    let is_gain = is_its_gain(song, line, item.id);
    if clicks > 1 {
        return Err(if is_gain && on_it {
            set_gain(&[item], 1.0 / gain(item).max(1e-9))
        } else {
            let added = gesture::add(&own, &view, time, height, steps(line), true);
            Comes::Ride(made(&own, new, added))
        });
    }
    match (on_it, is_gain) {
        // With Shift anywhere on it: a line full of points hides its gain.
        _ if line == Line::Volume && held.shift => grab(Does::Gain),
        (true, true) => grab(Does::Gain),
        (true, false) => grab(Does::New),
        (false, _) => grab(Does::Band),
    }
}

/// The gain of each of `items` times `by`, all the same: none past the most
/// one can be.
fn set_gain(items: &[&Item], by: f64) -> Comes {
    let loudest = items.iter().map(|item| gain(item)).fold(0.0, f64::max);
    let by = if loudest > 0.0 { by.min(MAX_GAIN / loudest) } else { by };
    let actions = items.iter().filter_map(|item| {
        let was = gain(item);
        let now = (was * by).clamp(0.0, MAX_GAIN);
        let set = AudioItemAction::SetItemGain { id: item.id, gain: now };
        (now != was)
            .then(|| set.to_item_action(&Items::from_items([(*item).clone()])).ok())
            .flatten()
    });
    let actions: Vec<ItemAction> = actions.collect();
    if actions.is_empty() { Comes::Nothing } else { Comes::Gain(actions) }
}

/// The gain of `items` put back: the first of them as recorded, the rest
/// kept as far from it as they were.
#[must_use]
pub fn gain_reset(items: &[&Item]) -> Vec<ItemAction> {
    let first = items.first().map_or(1.0, |item| gain(item));
    match set_gain(items, 1.0 / first.max(1e-9)) {
        Comes::Gain(actions) => actions,
        _ => Vec::new(),
    }
}

/// What `grab`, dragged to `to`, comes to. `together` are the items edited
/// with it, it among them, `picked` the points picked.
#[must_use]
pub fn dragged(song: Song, line: Line, grab: &Grab, together: &[&Item], picked: Option<&PointSet>, to: (f64, f64)) -> Comes {
    let Some(item) = song.items.get(grab.item) else {
        return Comes::Nothing;
    };
    let (own, new) = envelope(song.automation, line, item.id);
    let clock = Clock::of(item, &own, song.tempo);
    // Never outside the item.
    let inside = |at: f64| clock.own(at.clamp(item.position, item.end()));
    let view = gesture::View {
        per_pixel: 1.0,
        height: 1.0,
        grid: None,
    };
    let up = to.1 - grab.at.1;
    let ride = |action: Option<AutomationAction>| action.map_or(Comes::Nothing, |action| Comes::Ride(made(&own, new, action)));
    match &grab.does {
        Does::Point(point) => {
            let Some(index) = own.index_of(*point) else { return Comes::Nothing };
            let was = own.points[index];
            let by = clock.own(to.0) - clock.own(grab.at.0);
            let with = picked.filter(|set| set.envelope == own.id && set.ids.len() > 1 && set.ids.contains(point));
            if let Some(set) = with {
                let ids: Vec<PointId> = set.ids.iter().copied().filter(|id| own.index_of(*id).is_some()).collect();
                let times = ids.iter().filter_map(|id| Some(own.points[own.index_of(*id)?].at));
                let (first, last) = times.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), at| (a.min(at), b.max(at)));
                let by = by.max(-first).min((clock.own(item.end()) - last).max(0.0));
                return ride(gesture::drag_selection(&own, &ids, by, up));
            }
            let at = (was.at + by).clamp(0.0, clock.own(item.end()).max(was.at));
            let height = Scale::of(&own.target).height(was.value) + up;
            ride(gesture::drag(&own, &view, *point, at, height.clamp(0.0, 1.0), steps(line), true))
        }
        Does::New => ride(Some(gesture::add(&own, &view, inside(to.0), to.1, steps(line), true))),
        Does::Gain => {
            let scale = Scale::of(&target(Line::Volume, item.id).address());
            // From where it's drawn: one louder than the lane goes stays so.
            let base = scale.height(gain(item)).clamp(0.0, 1.0);
            let (was, now) = (scale.value(base), scale.value((base + up).clamp(0.0, 1.0)));
            if gain(item) > 0.0 && was > 0.0 {
                set_gain(together, now / was)
            } else {
                // From silence there's nothing to go up from but itself.
                let set = AudioItemAction::SetItemGain { id: item.id, gain: now };
                set.to_item_action(song.items)
                    .map_or(Comes::Nothing, |action| Comes::Gain(vec![action]))
            }
        }
        Does::Band => {
            let ids = gesture::marquee(&own, (clock.own(grab.at.0), grab.at.1), (clock.own(to.0), to.1));
            Comes::Pick((!ids.is_empty()).then_some(PointSet { envelope: own.id, ids }))
        }
        Does::Path(path) => {
            let drawn: Vec<(f64, f64)> = path.iter().map(|&(at, height)| (inside(at), height)).collect();
            if line == Line::Mute {
                let points = drawn.iter().map(|&(at, height)| {
                    let mut point = Point::new(at, f64::from(u8::from(height >= 0.5)));
                    point.shape = curve::Shape::Square;
                    point
                });
                let mut points: Vec<Point> = points.collect();
                points.sort_by(|a, b| a.at.total_cmp(&b.at));
                points.dedup_by(|b, a| a.value == b.value);
                return ride(gesture::pencil_values(&own, points, None));
            }
            ride(gesture::pencil(&own, &drawn, THINNED))
        }
    }
}

/// A path being drawn, gone on to `to`: what it went back over is drawn
/// again.
pub fn drawn_on(path: &mut Vec<(f64, f64)>, to: (f64, f64)) {
    let Some(&(last, _)) = path.last() else {
        return path.push(to);
    };
    let first = path[0].0;
    if to.0 < last && last > first {
        path.retain(|(at, _)| *at < to.0 || *at > last);
    } else if to.0 > last && last < first {
        path.retain(|(at, _)| *at > to.0 || *at < last);
    } else {
        path.retain(|(at, _)| *at != to.0);
    }
    path.push(to);
}

/// The lines of the items each lane plays, as they're drawn.
#[must_use]
pub fn drawn(song: Song, line: Line, lanes: &[&[Item]], picked: Option<&PointSet>) -> Vec<Ridden> {
    let own: HashMap<ItemId, &Envelope> = song
        .automation
        .envelopes()
        .iter()
        .filter_map(|envelope| {
            let on = Target::from_address(&envelope.target)?;
            let item = match (line, on) {
                (Line::Volume, Target::ItemVolume(item))
                | (Line::Pan, Target::ItemPan(item))
                | (Line::Mute, Target::ItemMute(item))
                | (Line::Pitch, Target::ItemPitch(item)) => item,
                _ => return None,
            };
            (!envelope.points.is_empty()).then_some((item, envelope))
        })
        .collect();
    let mut out = Vec::new();
    for (lane, items) in lanes.iter().enumerate() {
        for item in items.iter() {
            let (from, to) = (item.position, item.end());
            let Some(envelope) = own.get(&item.id) else {
                let target = target(line, item.id).address();
                let value = if line == Line::Volume {
                    gain(item)
                } else {
                    automation::neutral(&target)
                };
                let height = Scale::of(&target).height(value);
                out.push(Ridden {
                    lane,
                    from,
                    to,
                    line: vec![(from, height), (to, height)],
                    ..Ridden::default()
                });
                continue;
            };
            // A piece of a take in a comp: its envelope counts from the take.
            let whole = song.items.get(item.id).unwrap_or(item);
            let clock = Clock::of(whole, envelope, song.tempo);
            let scale = Scale::of(&envelope.target);
            let picked = picked.filter(|set| set.envelope == envelope.id);
            out.push(Ridden {
                lane,
                from,
                to,
                line: curve(envelope, &clock, &scale, (from, to)),
                points: envelope
                    .identified()
                    .map(|(id, point)| {
                        (
                            clock.song(point.at),
                            scale.height(point.value),
                            picked.is_some_and(|set| set.ids.contains(&id)),
                        )
                    })
                    .filter(|(at, ..)| (from - 1e-9..=to + 1e-9).contains(at))
                    .collect(),
                off: envelope.bypassed,
            });
        }
    }
    out
}

/// How many straight parts a bend between two points is drawn as.
const BENDS: u32 = 16;

fn curve(envelope: &Envelope, clock: &Clock, scale: &Scale, (from, to): (f64, f64)) -> Vec<(f64, f64)> {
    let height = |own: f64| scale.height(envelope.value_at(own).unwrap_or_default());
    let mut out = vec![(from, height(clock.own(from)))];
    for (n, point) in envelope.points.iter().enumerate() {
        let at = clock.song(point.at);
        if let Some(before) = n.checked_sub(1).map(|n| envelope.points[n]) {
            // Up to a jump, then the jump.
            for step in 1..BENDS {
                let own = before.at + (point.at - before.at) * f64::from(step) / f64::from(BENDS);
                out.push((clock.song(own), height(own)));
            }
            if before.shape == curve::Shape::Square {
                out.push((at, scale.height(before.value)));
            }
        }
        out.push((at, scale.height(point.value)));
    }
    out.push((to, height(clock.own(to))));
    out.retain(|(at, _)| (from..=to).contains(at));
    out
}

/// Where the pointer is up a lane whose top is `top` pixels down.
#[must_use]
pub fn height(y: f64, top: f64, camera: &Camera) -> f64 {
    line_height(y - top, camera.lane - 1.0)
}

/// What a drag comes to, in words.
#[must_use]
pub fn said(song: Song, line: Line, comes: &Comes) -> Option<String> {
    let value = match comes {
        Comes::Gain(actions) => {
            let ItemAction::SetItemData { data, .. } = actions.first()? else {
                return None;
            };
            return Some(level(AudioItem::from_data(data)?.gain));
        }
        Comes::Ride(AutomationAction::MovePoint { to, .. }) => to.value,
        Comes::Ride(AutomationAction::AddPoint { point, .. }) => point.value,
        Comes::Ride(AutomationAction::AddEnvelope { envelope }) => envelope.points.last()?.value,
        Comes::Ride(AutomationAction::WritePoints { points, .. }) => points.last()?.value,
        Comes::Ride(AutomationAction::MovePoints { set, by_value, .. }) => {
            let own = song.automation.get(set.envelope)?;
            let was = own.points[own.index_of(*set.ids.first()?)?].value;
            let space = automation::edits::to_space(&own.target, was) + by_value;
            automation::edits::from_space(&own.target, space)
        }
        _ => return None,
    };
    Some(match line {
        Line::Volume => level(value),
        Line::Pan if value.abs() < 0.005 => "Centre".into(),
        Line::Pan => format!("{:.0} % {}", value.abs() * 100.0, if value < 0.0 { "left" } else { "right" }),
        Line::Mute => if value >= 0.5 { "Muted" } else { "Heard" }.into(),
        Line::Pitch => format!("{value:+.2} st"),
    })
}

/// A gain in dB, in words.
#[must_use]
pub fn level(gain: f64) -> String {
    if gain > 0.0 {
        format!("{:+.1} dB", 20.0 * gain.log10())
    } else {
        "Silent".into()
    }
}
