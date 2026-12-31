//! What a lighting item contributes at a time: the one function the view
//! and the player both call, so what's drawn is what plays.

use alloc::vec::Vec;

use item::{Item, ItemId};
use tempo_map::TempoMap;
use time::Seconds;

use crate::{Attributes, Blend, Clip, ClipContent, ClipFan, ClipId, ClipParam, LaneId, LightingItem, MAX_NESTING, Target};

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
    /// How fast its content runs against the song's beats: the clip's
    /// speed × every enclosing clip's × the item's rate.
    pub speed: f64,
    /// Where a looping effect starts in its cycle, 0 to 1.
    pub phase: f64,
    /// 0 to 1: intensity × fade in × fade out (× the item's and every
    /// enclosing clip's).
    pub level: f64,
    /// 0 to 1: the fades alone (in × out, the clip's, the item's and every
    /// enclosing clip's): how far a layer has crossfaded from what's under
    /// it, as a desk's fader moves it. `level` over `fade` is its scale.
    pub fade: f64,
    pub blend: Blend,
    pub priority: u8,
    /// The clip's fade and delay fan, if it has one.
    pub fan: Option<ClipFan>,
    /// What it sets of the fixtures: its lanes'.
    pub attributes: Attributes,
    /// How far its effect swings, times what it's written as.
    pub size: f64,
    /// How much further its content is than at a steady speed, in beats of
    /// content: what its envelopes have put it ahead (`at` has it in it).
    /// What runs on the show's clock is as much further.
    pub ahead: f64,
}

/// One take of an item's cue stack ([`LightingItem::takes`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    /// Where it's taken, in beats of the item's content.
    pub start: f64,
    /// Its crossfade from what the stack showed, in beats: the longest
    /// fade in of the clips starting there.
    pub fade_in: f64,
    /// It keeps what the stack showed that its clips don't set (a cue
    /// that doesn't block).
    pub tracks: bool,
    /// The clips whose content is its cue, in the order taken.
    pub clips: Vec<ClipId>,
}

/// A fade's level at `t` into a span of `length` with fades `fade_in` and
/// `fade_out`: linear, as an item's (`item::FadeShape::Linear`).
fn envelope(t: f64, length: f64, fade_in: f64, fade_out: f64) -> f64 {
    let rising = if fade_in > 0.0 { (t / fade_in).clamp(0.0, 1.0) } else { 1.0 };
    let falling = if fade_out > 0.0 {
        ((length - t) / fade_out).clamp(0.0, 1.0)
    } else {
        1.0
    };
    rising.min(falling)
}

/// The rest of `x` after whole `period`s, never negative.
fn wrap(x: f64, period: f64) -> f64 {
    let r = x % period;
    if r < 0.0 { r + period } else { r }
}

/// One clip's part in what the stage does at a moment, borrowed from the
/// items it came through: what [`LightingItem::visit`] hands over, so a
/// real-time caller sees every contribution without allocating.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContributionRef<'a> {
    /// The clips it came through, outermost first.
    pub path: &'a [ClipId],
    pub lane: LaneId,
    /// What plays; never `ClipContent::Item`.
    pub content: &'a ClipContent,
    /// Who it plays on: the innermost lane's target that's set.
    pub target: Option<&'a Target>,
    pub at: f64,
    /// How fast its content runs ([`Contribution::speed`]).
    pub speed: f64,
    pub phase: f64,
    pub level: f64,
    /// The fades alone ([`Contribution::fade`]).
    pub fade: f64,
    pub blend: Blend,
    pub priority: u8,
    pub fan: Option<&'a ClipFan>,
    /// [`Contribution::attributes`].
    pub attributes: Attributes,
    /// [`Contribution::size`].
    pub size: f64,
    /// [`Contribution::ahead`].
    pub ahead: f64,
}

impl ContributionRef<'_> {
    /// The same contribution, owned.
    #[must_use]
    pub fn to_owned(&self) -> Contribution {
        Contribution {
            path: self.path.to_vec(),
            lane: self.lane,
            content: self.content.clone(),
            target: self.target.cloned(),
            at: self.at,
            speed: self.speed,
            phase: self.phase,
            level: self.level,
            fade: self.fade,
            blend: self.blend,
            priority: self.priority,
            fan: self.fan.cloned(),
            attributes: self.attributes,
            size: self.size,
            ahead: self.ahead,
        }
    }
}

/// How a nested item is found: `nested(id, f)` calls `f` with the item
/// `id` names, or doesn't call it when there's none.
pub type Nested<'n> = dyn Fn(ItemId, &mut dyn FnMut(&LightingItem)) + 'n;

/// The longest path a contribution has: the item's own clip and one per
/// nesting.
const MAX_PATH: usize = MAX_NESTING + 2;

impl LightingItem {
    /// What every clip playing at `beat` (beats from the start of the
    /// item's content) contributes, in stacking order: lower priority
    /// first, then lanes top to bottom, so a later one is on top of an
    /// earlier one. Muted lanes and clips play nothing. A nested item is
    /// looked up by `nested` and opened, at most [`MAX_NESTING`] deep.
    pub fn contributions_at(&self, beat: f64, nested: &dyn Fn(ItemId) -> Option<LightingItem>) -> Vec<Contribution> {
        let mut out = Vec::new();
        let lookup = |id: ItemId, f: &mut dyn FnMut(&LightingItem)| {
            if let Some(inner) = nested(id) {
                f(&inner);
            }
        };
        self.visit_at(beat, &lookup, &mut |c| out.push(c.to_owned()));
        out.sort_by_key(|c| c.priority);
        out
    }

    /// What `item` (this item's place on the timeline) contributes at
    /// `at` seconds, through the project's `tempo` map: its content starts
    /// at `position − offset` seconds, runs at its `rate`, and the item's
    /// mute and fades apply. Outside the item, nothing.
    pub fn contributions(
        &self,
        item: &Item,
        at: Seconds,
        tempo: &TempoMap,
        nested: &dyn Fn(ItemId) -> Option<LightingItem>,
    ) -> Vec<Contribution> {
        let mut out = Vec::new();
        let lookup = |id: ItemId, f: &mut dyn FnMut(&LightingItem)| {
            if let Some(inner) = nested(id) {
                f(&inner);
            }
        };
        self.visit(item, at, tempo, &lookup, &mut |c| out.push(c.to_owned()));
        out.sort_by_key(|c| c.priority);
        out
    }

    /// [`contributions`](Self::contributions), handed to `f` one by one in
    /// the order the clips are walked (lanes top to bottom, nested items
    /// opened in place), **not** sorted by priority: a stable sort by
    /// priority of what `f` sees is what `contributions` returns. Nothing
    /// is allocated or cloned: what the live evaluator calls each frame.
    pub fn visit(&self, item: &Item, at: Seconds, tempo: &TempoMap, nested: &Nested<'_>, f: &mut dyn FnMut(ContributionRef<'_>)) {
        let t = at.0 - item.position;
        if item.muted || t < 0.0 || t >= item.length {
            return;
        }
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        let beat = (tempo.beats_at(at).0 - origin) * item.rate;
        let level = envelope(t, item.length, item.fade_in.seconds, item.fade_out.seconds);
        self.visit_at(beat, nested, &mut |c| {
            f(ContributionRef {
                level: c.level * level,
                fade: c.fade * level,
                speed: c.speed * item.rate,
                ..c
            })
        });
    }

    /// Every clip at `beat` of the content, as [`visit`](Self::visit)
    /// hands them over.
    pub fn visit_at(&self, beat: f64, nested: &Nested<'_>, f: &mut dyn FnMut(ContributionRef<'_>)) {
        self.walk(Some(beat), nested, &Context::top(), f);
    }

    /// Every clip that can contribute, at any time (muted lanes and clips
    /// left out, nested items opened): each one's path, content and
    /// target, as [`visit`](Self::visit) would hand it over when it plays.
    /// What a player prepares ahead, once per clip.
    pub fn leaves(&self, nested: &Nested<'_>, f: &mut dyn FnMut(ContributionRef<'_>)) {
        self.walk(None, nested, &Context::top(), f);
    }

    /// The clips playing at `beat` (every clip when `None`), nested items
    /// opened.
    fn walk(&self, beat: Option<f64>, nested: &Nested<'_>, outer: &Context<'_>, f: &mut dyn FnMut(ContributionRef<'_>)) {
        if outer.depth > MAX_NESTING {
            return;
        }
        for lane in self.lanes.iter().filter(|lane| !lane.muted) {
            let mut visit_clip = |clip: &Clip| {
                // Lanes inside lanes set what both do.
                let Some(attributes) = outer.attributes.and(lane.attributes) else {
                    return;
                };
                let (at, level, fade, size, ahead) = match beat {
                    Some(beat) => {
                        let t = beat - clip.start;
                        // A crossfade is the player's to make, from the clip
                        // before (or, in the cue stack, from what the stack
                        // showed); the level doesn't also rise from nothing.
                        let stacked = outer.depth == 0 && lane.attributes == Attributes::All && clip.stacks();
                        let fade_in = if stacked || self.follows(clip).is_some() {
                            0.0
                        } else {
                            clip.fade_in
                        };
                        let fade = outer.fade * envelope(t, clip.length, fade_in, clip.fade_out);
                        let level = outer.level
                            * clip.intensity
                            * envelope(t, clip.length, fade_in, clip.fade_out)
                            * clip.param_at(ClipParam::Level, t);
                        let further = clip.param_at(ClipParam::Offset, t);
                        let ahead = clip.speed * outer.ahead + clip.rate_ahead(t) + further;
                        let mut at = clip.content_at(t) + further;
                        if clip.looped
                            && let Some(period) = clip.loop_beats.or_else(|| self.content_length(clip, nested)).filter(|p| *p > 0.0)
                        {
                            at = wrap(at, period);
                        }
                        // Pulled back past its start, it waits there.
                        let size = outer.size * clip.param_at(ClipParam::Size, t);
                        (Some(at.max(0.0)), level, fade, size, ahead)
                    }
                    None => (None, outer.level, outer.fade, 1.0, 0.0),
                };
                let mut path = outer.path;
                path[outer.depth] = clip.id;
                let depth = outer.depth + 1;
                let target = clip.target.as_ref().or(lane.target.as_ref()).or(outer.target);
                let speed = outer.speed * clip.speed;
                match &clip.content {
                    ClipContent::Item { item } => {
                        if outer.visited[..outer.depth].contains(item) {
                            return;
                        }
                        let mut visited = outer.visited;
                        visited[outer.depth] = *item;
                        nested(*item, &mut |inner: &LightingItem| {
                            let context = Context {
                                path,
                                depth,
                                level,
                                fade,
                                speed,
                                target,
                                visited,
                                attributes,
                                size,
                                ahead,
                            };
                            inner.walk(at, nested, &context, f);
                        });
                    }
                    content => f(ContributionRef {
                        path: &path[..depth],
                        lane: lane.id,
                        content,
                        target,
                        at: at.unwrap_or(0.0),
                        speed,
                        phase: clip.phase,
                        level,
                        fade,
                        blend: clip.blend,
                        priority: clip.priority,
                        fan: clip.fan.as_ref(),
                        attributes,
                        size,
                        ahead,
                    }),
                }
            };
            if let Some(beat) = beat {
                // Real-time path (zero allocations): filter to clips active at
                // `beat` *before* picking the next in start-time order, so a
                // lane with hundreds of clips does O(N) instead of O(N^2).
                let mut last: Option<&Clip> = None;
                while let Some(next) = self
                    .clips
                    .values()
                    .filter(|clip| {
                        clip.lane == lane.id
                            && !clip.muted
                            && clip.start <= beat
                            && beat < clip.end()
                            && last.is_none_or(|prev| clip.start.total_cmp(&prev.start).then(clip.id.cmp(&prev.id)).is_gt())
                    })
                    .min_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)))
                {
                    last = Some(next);
                    visit_clip(next);
                }
            } else {
                // Control-side `leaves()` walk: O(N log N) sort instead of O(N^2).
                let mut lane_clips: Vec<&Clip> = self.clips.values().filter(|clip| clip.lane == lane.id && !clip.muted).collect();
                lane_clips.sort_unstable_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
                for clip in lane_clips {
                    visit_clip(clip);
                }
            }
        }
    }

    /// The clip `clip` takes over from: for a palettes clip that tracks
    /// or fades in, the palettes clip before it on its lane that ends
    /// where it starts. A fade in is then a crossfade from that clip (as a
    /// cue fades from the one before: every attribute the two share moves
    /// from one to the other; one only the old one set falls to rest), and
    /// a clip that tracks keeps what that one set and it doesn't. Found by
    /// a pass over the clips, allocating nothing.
    #[must_use]
    pub fn follows(&self, clip: &Clip) -> Option<&Clip> {
        if !(clip.tracks || clip.fade_in > 0.0) || !clip.content.is_set() {
            return None;
        }
        self.clips.values().find(|before| {
            before.lane == clip.lane
                && before.id != clip.id
                && !before.muted
                && before.content.is_set()
                && (before.end() - clip.start).abs() < 1e-9
        })
    }

    /// The item's cue stack: its own clips that [stack](Clip::stacks), on
    /// unmuted lanes, played as one cue list is, so what one leaves and
    /// the next doesn't touch tracks, and a fixture dark until a later
    /// take moves in black. A take wherever such a clip starts or ends,
    /// in time order. One tracks when clips start there, every one of
    /// them tracks, and every clip ending there hands over to one
    /// starting on its lane: its cue is the clips starting there. Else
    /// it blocks: its cue is every stacked clip playing from there on,
    /// each that tracks after the clips it follows. A cue's clips are in
    /// the order they were laid down (by start, then by id): a player
    /// sets their palettes lane by lane, as the item stacks them, then
    /// runs their effects in this order, a later one over an earlier.
    /// Where they all end, a take of nothing.
    #[must_use]
    pub fn takes(&self) -> Vec<Take> {
        const NEAR: f64 = 1e-9;
        let stacked: Vec<&Clip> = self
            .lanes
            .iter()
            .filter(|lane| !lane.muted && lane.attributes == Attributes::All)
            .flat_map(|lane| self.clips_in_order(lane.id))
            .filter(|clip| clip.stacks())
            .collect();
        let mut times: Vec<f64> = stacked.iter().flat_map(|clip| [clip.start, clip.end()]).collect();
        times.sort_by(f64::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < NEAR);
        let mut takes = Vec::with_capacity(times.len());
        for at in times {
            let starting: Vec<&Clip> = stacked.iter().copied().filter(|clip| (clip.start - at).abs() < NEAR).collect();
            let handed_over = |ended: &&Clip| starting.iter().any(|clip| clip.lane == ended.lane);
            let tracks = !starting.is_empty()
                && starting.iter().all(|clip| clip.tracks)
                && stacked.iter().filter(|clip| (clip.end() - at).abs() < NEAR).all(handed_over);
            let mut clips = Vec::new();
            if tracks {
                clips.extend(starting.iter().copied());
            } else {
                for clip in stacked.iter().filter(|clip| clip.start < at + NEAR && clip.end() > at + NEAR) {
                    clips.push(*clip);
                    let mut here = *clip;
                    while here.tracks && clips.len() <= self.clips.len() {
                        let Some(before) = self.follows(here).filter(|before| before.stacks()) else {
                            break;
                        };
                        clips.push(before);
                        here = before;
                    }
                }
            }
            clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
            clips.dedup_by_key(|clip| clip.id);
            let clips = clips.into_iter().map(|clip| clip.id).collect();
            let fade_in = starting.iter().map(|clip| clip.fade_in).fold(0.0, f64::max);
            takes.push(Take {
                start: at,
                fade_in,
                tracks,
                clips,
            });
        }
        takes
    }

    fn content_length(&self, clip: &Clip, nested: &Nested<'_>) -> Option<f64> {
        match &clip.content {
            ClipContent::Item { item } => {
                let mut length = None;
                nested(*item, &mut |inner| length = Some(inner.length()));
                length
            }
            ClipContent::Effect { bars: Some(bars), .. } => Some(bars * 4.0),
            _ => None,
        }
    }
}

/// What an enclosing clip passes to a nested item's clips: on the stack,
/// so walking allocates nothing.
#[derive(Clone, Copy)]
struct Context<'t> {
    path: [ClipId; MAX_PATH],
    /// How many of `path` (and `visited`) are in use.
    depth: usize,
    level: f64,
    fade: f64,
    speed: f64,
    target: Option<&'t Target>,
    visited: [ItemId; MAX_PATH],
    attributes: Attributes,
    size: f64,
    ahead: f64,
}

impl Context<'_> {
    fn top() -> Context<'static> {
        Context {
            path: [ClipId(0); MAX_PATH],
            depth: 0,
            level: 1.0,
            fade: 1.0,
            speed: 1.0,
            target: None,
            visited: [ItemId(0); MAX_PATH],
            attributes: Attributes::All,
            size: 1.0,
            ahead: 0.0,
        }
    }
}
