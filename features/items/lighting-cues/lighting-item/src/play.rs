//! What a lighting item contributes at a time: the one function the view
//! and the player both call, so what's drawn is what plays.

use alloc::vec::Vec;

use item::{Item, ItemId};
use tempo_map::TempoMap;
use time::Seconds;

use crate::{Blend, Clip, ClipContent, ClipId, LaneId, LightingItem, MAX_NESTING, Target};

/// One clip's part in what the stage does at a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Contribution {
    /// The clips it came through, outermost first: one for a clip of the
    /// item itself, more for a clip inside a nested item.
    pub path: Vec<ClipId>,
    pub lane: LaneId,
    /// What plays. Never `ClipContent::Item`: a nested item is opened into
    /// its own clips' contributions.
    pub content: ClipContent,
    /// Who it plays on: the innermost lane's target that's set, else the
    /// content's own.
    pub target: Option<Target>,
    /// Where in its content it is, in beats of content (after offset,
    /// speed and loop).
    pub at: f64,
    /// Where a looping effect starts in its cycle, 0 to 1.
    pub phase: f64,
    /// 0 to 1: intensity × fade in × fade out (× the item's and every
    /// enclosing clip's).
    pub level: f64,
    pub blend: Blend,
    pub priority: u8,
}

/// A fade's level at `t` into a span of `length` with fades `fade_in` and
/// `fade_out`: linear, as an item's (`item::FadeShape::Linear`).
fn envelope(t: f64, length: f64, fade_in: f64, fade_out: f64) -> f64 {
    let rising = if fade_in > 0.0 { (t / fade_in).clamp(0.0, 1.0) } else { 1.0 };
    let falling = if fade_out > 0.0 { ((length - t) / fade_out).clamp(0.0, 1.0) } else { 1.0 };
    rising.min(falling)
}

/// The rest of `x` after whole `period`s, never negative.
fn wrap(x: f64, period: f64) -> f64 {
    let r = x % period;
    if r < 0.0 { r + period } else { r }
}

impl LightingItem {
    /// What every clip playing at `beat` (beats from the start of the
    /// item's content) contributes, in stacking order: lower priority
    /// first, then lanes top to bottom, so a later one is on top of an
    /// earlier one. Muted lanes and clips play nothing. A nested item is
    /// looked up by `nested` and opened, at most [`MAX_NESTING`] deep.
    pub fn contributions_at(&self, beat: f64, nested: &dyn Fn(ItemId) -> Option<LightingItem>) -> Vec<Contribution> {
        let mut out = Vec::new();
        self.collect(beat, nested, &Context::top(), &mut out);
        out.sort_by_key(|c| c.priority);
        out
    }

    /// What `item` (this item's place on the timeline) contributes at
    /// `at` seconds, through the project's `tempo` map: its content starts
    /// at `position − offset` seconds, runs at its `rate`, and the item's
    /// mute and fades apply. Outside the item, nothing.
    pub fn contributions(&self, item: &Item, at: Seconds, tempo: &TempoMap, nested: &dyn Fn(ItemId) -> Option<LightingItem>) -> Vec<Contribution> {
        let t = at.0 - item.position;
        if item.muted || t < 0.0 || t >= item.length {
            return Vec::new();
        }
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        let beat = (tempo.beats_at(at).0 - origin) * item.rate;
        let level = envelope(t, item.length, item.fade_in.seconds, item.fade_out.seconds);
        let mut out = self.contributions_at(beat, nested);
        for c in &mut out {
            c.level *= level;
        }
        out
    }

    fn collect(&self, beat: f64, nested: &dyn Fn(ItemId) -> Option<LightingItem>, outer: &Context, out: &mut Vec<Contribution>) {
        if outer.path.len() > MAX_NESTING {
            return;
        }
        for lane in self.lanes.iter().filter(|lane| !lane.muted) {
            for clip in self.clips_on(lane.id).filter(|clip| !clip.muted && clip.start <= beat && beat < clip.end()) {
                let t = beat - clip.start;
                let level = outer.level * clip.intensity * envelope(t, clip.length, clip.fade_in, clip.fade_out);
                let inner = self.content_length(clip, nested);
                let mut at = clip.offset + t * clip.speed;
                if clip.looped
                    && let Some(period) = clip.loop_beats.or(inner).filter(|p| *p > 0.0)
                {
                    at = wrap(at, period);
                }
                let mut path = outer.path.clone();
                path.push(clip.id);
                let target = lane.target.clone().or_else(|| outer.target.clone());
                match &clip.content {
                    ClipContent::Item { item } => {
                        if outer.visited.contains(item) {
                            continue;
                        }
                        let Some(inner_item) = nested(*item) else { continue };
                        let mut visited = outer.visited.clone();
                        visited.push(*item);
                        let context = Context {
                            path,
                            level,
                            target,
                            visited,
                        };
                        inner_item.collect(at, nested, &context, out);
                    }
                    content => out.push(Contribution {
                        path,
                        lane: lane.id,
                        content: content.clone(),
                        target,
                        at,
                        phase: clip.phase,
                        level,
                        blend: clip.blend,
                        priority: clip.priority,
                    }),
                }
            }
        }
    }

    fn content_length(&self, clip: &Clip, nested: &dyn Fn(ItemId) -> Option<LightingItem>) -> Option<f64> {
        match &clip.content {
            ClipContent::Item { item } => nested(*item).map(|inner| inner.length()),
            ClipContent::Effect { bars: Some(bars), .. } => Some(bars * 4.0),
            _ => None,
        }
    }
}

/// What an enclosing clip passes to a nested item's clips.
#[derive(Default)]
struct Context {
    path: Vec<ClipId>,
    level: f64,
    target: Option<Target>,
    visited: Vec<ItemId>,
}

impl Context {
    fn top() -> Context {
        Context {
            level: 1.0,
            ..Context::default()
        }
    }
}
