//! What a lighting item plays where that hangs on the rest of the song: a
//! clip pinned to a recording is where the recording is, and a cue list's
//! Go is the cue it comes to. Worked out by whoever hands items to the
//! player, before they play.

use alloc::{borrow::Cow, vec::Vec};

use item::{Item, ItemId, Items, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use show::{CueId, CueList, CueListId};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

use crate::{Clip, ClipContent, ClipId, LightingItem};

/// The stretch of another item's content a clip goes with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pin {
    /// The item, a recording for one.
    pub item: ItemId,
    /// Where in that item's content the clip starts, and for how long, in
    /// seconds.
    pub at: f64,
    pub length: f64,
}

/// What a clip does to a cue list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListStep {
    /// The next cue: the first, when none of the item's steps came before.
    Go,
    GoTo {
        cue: CueId,
    },
    /// The list let go.
    Release,
}

/// The song a lighting item is in.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub items: &'a Items,
    pub tempo: &'a TempoMap,
    pub lists: &'a [CueList],
}

/// Timeline seconds as beats of an item's content, and back.
struct Place<'a> {
    tempo: &'a TempoMap,
    origin: f64,
    rate: f64,
}

impl<'a> Place<'a> {
    fn of(item: &Item, tempo: &'a TempoMap) -> Place<'a> {
        Place {
            tempo,
            origin: tempo.beats_at(Seconds(item.position - item.offset)).0,
            rate: if item.rate > 0.0 { item.rate } else { 1.0 },
        }
    }

    fn beat(&self, seconds: f64) -> f64 {
        (self.tempo.beats_at(Seconds(seconds)).0 - self.origin) * self.rate
    }

    fn seconds(&self, beat: f64) -> f64 {
        self.tempo.seconds_at(Beats(self.origin + beat / self.rate)).0
    }
}

impl Pin {
    /// `clip` of the lighting item `lights` pinned where it is now to
    /// `source`. `None` when it would be pinned to nothing: a clip and an
    /// item that share no time.
    #[must_use]
    pub fn of(clip: &Clip, lights: &Item, source: &Item, tempo: &TempoMap) -> Option<Pin> {
        let place = Place::of(lights, tempo);
        let (start, end) = (place.seconds(clip.start), place.seconds(clip.end()));
        if end <= source.position || start >= source.end() {
            return None;
        }
        let (a, b) = (source.content_time(start), source.content_time(end));
        Some(Pin {
            item: source.id,
            at: a.min(b),
            length: (b - a).abs(),
        })
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.at.is_finite() && self.length.is_finite() && self.length > 0.0
    }
}

/// `clip` where its recording has it: moved and stretched with it, cut to
/// what of it plays. `None` when none of its part does. A recording that is
/// gone leaves the clip where it was.
fn pinned(clip: &Clip, pin: Pin, place: &Place<'_>, items: &Items) -> Option<Clip> {
    let let_go = || Clip { pin: None, ..clip.clone() };
    let Some(source) = items.get(pin.item) else { return Some(let_go()) };
    let (from, to) = source.timeline_span(pin.at, pin.at + pin.length);
    let (start, end) = (place.beat(from), place.beat(to));
    if end <= start {
        return None;
    }
    let mut here = let_go().stretched((end - start) / clip.length);
    here.start = start;
    let (first, last) = (place.beat(source.position).max(0.0), place.beat(source.end()));
    // A hair either way is the clocks' rounding, not a cut.
    const NEAR: f64 = 1e-6;
    if start < first - NEAR {
        here = here.started_later(first - start);
        here.fade_in = 0.0;
    }
    here.start = here.start.max(0.0);
    if here.end() > last + NEAR {
        here.length = last - here.start;
        here.fade_out = 0.0;
    }
    (here.length > NEAR).then(|| {
        here.fade_in = here.fade_in.min(here.length);
        here.fade_out = here.fade_out.min(here.length - here.fade_in);
        here
    })
}

/// The steps of `item`'s cue lists as the cues they come to, each playing
/// until its list's next step or `end`.
fn stepped(lights: &mut LightingItem, lists: &[CueList], end: f64) {
    let audible = |clip: &Clip| !clip.muted && lights.lane(clip.lane).is_some_and(|lane| !lane.muted);
    let mut steps: Vec<(f64, ClipId, CueListId, ListStep)> = lights
        .clips
        .values()
        .filter(|clip| audible(clip))
        .filter_map(|clip| match clip.content {
            ClipContent::Step { list, step } => Some((clip.start, clip.id, list, step)),
            _ => None,
        })
        .collect();
    steps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut comes: Vec<(ClipId, CueListId, CueId, f64)> = Vec::new();
    for (n, (_, clip, list, step)) in steps.iter().enumerate() {
        let Some(cues) = lists.iter().find(|l| l.id == *list) else {
            continue;
        };
        // The cue the step before left the list on.
        let before = steps[..n]
            .iter()
            .rfind(|(_, _, l, _)| l == list)
            .filter(|(_, _, _, step)| *step != ListStep::Release)
            .and_then(|(_, id, ..)| comes.iter().find(|(c, ..)| c == id))
            .and_then(|(_, _, cue, _)| cues.cues.iter().position(|c| c.id == *cue));
        let cue = match step {
            ListStep::Release => None,
            ListStep::GoTo { cue } => cues.cues.iter().find(|c| c.id == *cue),
            ListStep::Go => match before {
                None => cues.cues.first(),
                Some(at) => cues
                    .cues
                    .get(at + 1)
                    .or_else(|| if cues.wrap { cues.cues.first() } else { cues.cues.last() }),
            },
        };
        let until = steps[n + 1..].iter().find(|(_, _, l, _)| l == list).map_or(end, |(at, ..)| *at);
        if let Some(cue) = cue {
            comes.push((*clip, *list, cue.id, until));
        }
    }
    for (_, id, ..) in &steps {
        let found = comes.iter().find(|(clip, ..)| clip == id).copied();
        let length = |clip: &Clip| found.map(|(.., until)| until - clip.start).filter(|length| *length > 0.0);
        let Some((clip, length)) = lights.clips.get_mut(id).and_then(|clip| length(clip).map(|l| (clip, l))) else {
            lights.clips.remove(id);
            continue;
        };
        if let Some((_, list, cue, _)) = found {
            clip.content = ClipContent::Cue { list, cue };
            clip.length = length;
            clip.fade_in = clip.fade_in.min(length);
            clip.fade_out = clip.fade_out.min(length - clip.fade_in);
        }
    }
}

/// Whether a clip of `item` goes with item `other` ([`Pin`]): what `item`
/// plays is another when `other` moves.
#[must_use]
pub fn goes_with(item: &Item, other: ItemId) -> bool {
    #[expect(clippy::cast_precision_loss, reason = "as an item's number is stored")]
    let other = other.0 as f64;
    item.kind == crate::KIND
        && item
            .data
            .iter()
            .any(|(key, value)| key.ends_with(".pin.item") && matches!(value, KindValue::Number(n) if *n == other))
}

/// `item` as it plays in the song `around`: its pinned clips where their
/// recordings are, its cue lists' steps the cues they come to. As it is
/// when it has neither, or isn't a lighting item.
#[must_use]
pub fn resolved<'i>(item: &'i Item, around: Around<'_>) -> Cow<'i, Item> {
    let hangs = item.kind == crate::KIND
        && item.data.iter().any(|(key, value)| {
            key.ends_with(".pin.item") || (key.ends_with(".content") && matches!(value, KindValue::Text(t) if t.as_str() == "step"))
        });
    let Some(mut lights) = hangs.then(|| LightingItem::from_data(&item.data)).flatten() else {
        return Cow::Borrowed(item);
    };
    let place = Place::of(item, around.tempo);
    lights.clips = lights
        .clips
        .into_iter()
        .filter_map(|(id, clip)| match clip.pin {
            Some(pin) => pinned(&clip, pin, &place, around.items).map(|clip| (id, clip)),
            None => Some((id, clip)),
        })
        .collect();
    stepped(&mut lights, around.lists, place.beat(item.end()));
    Cow::Owned(Item {
        data: lights.to_data(),
        ..item.clone()
    })
}

/// A lighting item's fields `data` for a copy of it: what its clips point at
/// is the copy made with it (`copied`: what became of each item), and a clip
/// that went with a recording not copied along goes with none, or the copy's
/// would play where the first one does. `None` when nothing changes.
#[must_use]
pub fn copied(data: &item::KindData, copied: impl Fn(ItemId) -> Option<ItemId>) -> Option<item::KindData> {
    let was = LightingItem::from_data(data)?;
    let mut now = was.clone();
    for clip in now.clips.values_mut() {
        clip.pin = clip.pin.and_then(|pin| {
            Some(Pin {
                item: copied(pin.item)?,
                ..pin
            })
        });
        if let ClipContent::Item { item } = &mut clip.content {
            *item = copied(*item).unwrap_or(*item);
        }
    }
    (now != was).then(|| now.to_data())
}
