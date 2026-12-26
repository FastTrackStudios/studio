//! Writing pieces of a recording as items: a copy placed somewhere, a
//! stretched copy as one item per span of its stretch, an item trimmed to
//! what lies outside a stretch — and the old draw-out of a slice's decay
//! (`daw-view/src/stretch.rs` at `6985ad98f`) as marker spans.

use audio_item::AudioItem;
use comping::LaneId;
use item::{Fade, Item, ItemAction, ItemId};

use crate::takes::SOURCE;

/// How much of a slice's start a stretch leaves as it was, seconds: its
/// attack (`STRETCH_KEEP`, `stretch.rs:132`).
pub const STRETCH_KEEP: f64 = 0.030;
/// The slowest a stretched decay plays (`STRETCH_LEAST_RATE`, `stretch.rs:137`).
pub const STRETCH_LEAST_RATE: f64 = 0.85;
/// The slowest the far tail between two events is drawn (`TAIL_LEAST_RATE`).
pub const TAIL_LEAST_RATE: f64 = 0.1;
/// How much of a decay past the attack is still the event's body
/// (`STRETCH_BODY`, `stretch.rs:241`).
pub const STRETCH_BODY: f64 = 0.030;

/// How far before its recording's start a slice's may be and still be of
/// it, seconds: what rounding leaves.
const REACH: f64 = 1e-6;
/// Two times this close are one, seconds.
const GRAIN: f64 = 1e-9;

/// A stretch as the old engine wrote it: `(take time, content time)` pairs
/// from the item's start, in order. Each span between two plays its
/// content at `(content span) / (take span)`: its rate, the source's in it.
pub type Markers = Vec<(f64, f64)>;

/// What a piece of a recording becomes on the edit lane: where it plays,
/// for how long, from where in its content, how it fades, and (when
/// stretched) its markers.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub at: f64,
    pub length: f64,
    pub offset: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// None: played at the source's own rate throughout.
    pub markers: Option<Markers>,
}

/// How long two spans of one stretched copy sound together where the rate
/// changes, seconds: a stretched span starts on its own transform, not on
/// the sample before it, and unfaded that is a click.
const SPAN_JOIN: f64 = 0.005;

/// `item` cut down to start at `offset` in its content and play for
/// `length` at `rate`: every take's content, its stretch markers and where
/// it snaps left where a trim (`ItemAction::TrimItem`) leaves them.
/// Forwards only: an item that plays backwards starts from its content's
/// end, so it isn't cut here ([`plays_backwards`]).
pub(crate) fn cut_down(item: &Item, offset: f64, length: f64, rate: f64) -> Item {
    let by = offset - item.offset;
    let mut out = item.clone();
    (out.offset, out.length, out.rate) = (offset, length, rate);
    for take in &mut out.takes {
        take.offset = (take.offset + by).max(0.0);
    }
    // Counted in seconds played at the item's rate, so a new rate leaves
    // them where they are in its content.
    for marker in &mut out.stretch_markers {
        marker.position -= by;
    }
    // One that snaps where it starts still does.
    if item.snap_offset > 0.0 {
        out.snap_offset = ((item.snap_offset * item.rate - by) / rate).clamp(0.0, length.max(0.0));
    }
    out
}

/// The first of `items` that plays backwards, which no edit cuts yet: each
/// slice of it would start from the wrong place.
#[must_use]
pub fn plays_backwards(items: &[Item]) -> Option<&Item> {
    items.iter().find(|item| item.reversed)
}

/// The items `placed` is, copied from `source` onto `lane`: one when it
/// isn't stretched, else one per marker span at that span's rate, the
/// first fading in, the last out,
/// each fade fitted to its item. A span plays on into the next one's
/// start, crossfaded ([`SPAN_JOIN`]). One drawn out keeps in phase with
/// `guide`, a track's source lane, where one is given.
pub fn copies(source: &Item, lane: LaneId, placed: &Placed, guide: &[Item], new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    let spans: Vec<(f64, f64, f64, f64)> = match &placed.markers {
        None => vec![(0.0, placed.length, placed.offset, source.rate)],
        Some(markers) => markers
            .windows(2)
            .filter(|w| w[1].0 - w[0].0 > GRAIN)
            .map(|w| {
                let (t0, s0) = w[0];
                let (t1, s1) = w[1];
                (t0, t1 - t0, s0, (s1 - s0) / (t1 - t0))
            })
            .collect(),
    };
    let last = spans.len().saturating_sub(1);
    // Into the span after `k`, no further than half of it or than the
    // source's own content goes.
    let join = |k: usize| match spans.get(k + 1) {
        Some((from, length, _, _)) if k < last => {
            let (_, _, offset, rate) = spans[k];
            let spare = (source.offset + source.length * source.rate - offset) / rate - (from - spans[k].0);
            SPAN_JOIN.min(length / 2.0).min(spare).max(0.0)
        }
        _ => 0.0,
    };
    spans
        .iter()
        .enumerate()
        .map(|(k, (from, length, offset, rate))| {
            let mut item = cut_down(source, *offset, length + join(k), *rate);
            item.id = new_id();
            item.lane = Some(lane);
            item.position = placed.at + from;
            let fade_in = if k == 0 { placed.fade_in } else { join(k - 1) };
            let fade_out = if k == last { placed.fade_out } else { join(k) };
            recording_fades(&mut item, source, fade_in, fade_out);
            if (rate - source.rate).abs() > GRAIN {
                keep_pitch(&mut item, source);
                keep_in_phase(&mut item, source, guide);
            }
            ItemAction::AddItem { item }
        })
        .collect()
}

/// `source` (another track's source lane) cut as `slices` are cut from
/// `whole`, onto `lane`: each slice's stretch of the recording, played
/// where, as fast and with the fades the slice does. What of it `source`
/// hasn't got is left out; what it has before `whole` starts or after it
/// ends goes on from the first slice or the last.
pub fn alike(
    slices: &[Item],
    whole: &[Item],
    source: &[Item],
    lane: LaneId,
    guide: &[Item],
    new_id: &mut dyn FnMut() -> ItemId,
) -> Vec<ItemAction> {
    let mut out = Vec::new();
    let begins = whole.iter().map(|item| item.position).fold(f64::INFINITY, f64::min);
    let ends = whole.iter().map(Item::end).fold(0.0, f64::max);
    let first = slices.iter().map(|item| item.position).fold(f64::INFINITY, f64::min);
    let last = slices.iter().map(Item::end).fold(0.0, f64::max);
    for slice in slices {
        // Where in the song that was recorded, and how much of it goes by
        // in a second of the slice.
        let content = |whole: &Item| (slice.offset - whole.offset, whole.length * whole.rate);
        let Some(cut_from) = whole
            .iter()
            .filter(|whole| whole.data.get(SOURCE) == slice.data.get(SOURCE))
            .filter(|whole| (-REACH..content(whole).1).contains(&content(whole).0))
            .min_by(|a, b| {
                let far = |whole: &Item| (whole.timeline_time(slice.offset) - slice.position).abs();
                far(a).total_cmp(&far(b))
            })
        else {
            continue;
        };
        let from = cut_from.timeline_time(slice.offset);
        let began = from;
        let speed = slice.rate / cut_from.rate;
        let to = from + slice.length * speed;
        // The kit's own ends are no cuts: a mic that rings on is heard on.
        let as_was = (speed - 1.0).abs() <= GRAIN;
        let from = if as_was && slice.position <= first && from <= begins + REACH {
            (from - slice.position).max(0.0)
        } else {
            from
        };
        let to = if as_was && slice.end() >= last && to >= ends - REACH {
            f64::INFINITY
        } else {
            to
        };
        for mine in source.iter().filter(|mine| mine.position < to - GRAIN && mine.end() > from + GRAIN) {
            let (start, end) = (mine.position.max(from), mine.end().min(to));
            let mut item = cut_down(mine, mine.content_time(start), (end - start) / speed, mine.rate * speed);
            item.id = new_id();
            item.lane = Some(lane);
            item.position = slice.position + (start - began) / speed;
            let fade_in = if start > from {
                mine.fade_in.seconds
            } else {
                slice.fade_in.seconds
            };
            let fade_out = if end < to { mine.fade_out.seconds } else { slice.fade_out.seconds };
            recording_fades(&mut item, mine, fade_in, fade_out);
            item.muted = mine.muted || slice.muted;
            if (speed - 1.0).abs() > GRAIN {
                keep_pitch(&mut item, mine);
                keep_in_phase(&mut item, mine, guide);
            }
            out.push(ItemAction::AddItem { item });
        }
    }
    out
}

/// Keep a whole recording fade at its own edge, with its original shape.
/// A partial one is carried by the volume envelope instead.
fn recording_fades(item: &mut Item, source: &Item, mut fade_in: f64, mut fade_out: f64) {
    let start = source.timeline_time(item.offset) - source.position;
    let speed = item.rate / source.rate;
    let end = start + item.length * speed;
    let (head, tail) = editing::render::partial_fades(source, start, end);
    if head && fade_in > editing::render::SEAM_LIMIT {
        fade_in = 0.0;
    } else if start.abs() < 1e-6 && source.fade_in.seconds > editing::render::SEAM_LIMIT {
        fade_in = if head { 0.0 } else { source.fade_in.seconds / speed };
    }
    if tail && fade_out > editing::render::SEAM_LIMIT {
        fade_out = 0.0;
    } else if (end - source.length).abs() < 1e-6 && source.fade_out.seconds > editing::render::SEAM_LIMIT {
        fade_out = if tail { 0.0 } else { source.fade_out.seconds / speed };
    }
    (item.fade_in, item.fade_out) = fitted(fade_in, fade_out, item.length);
    shaped(item, source);
}

/// `item`, cut from `source`, fading where it has the source's own start or
/// end as the source does there: straight only where it was cut.
fn shaped(item: &mut Item, source: &Item) {
    const NEAR: f64 = 1e-6;
    let ends = |item: &Item| item.offset + item.length * item.rate;
    if (item.offset - source.offset).abs() < NEAR {
        (item.fade_in.shape, item.fade_in.curve) = (source.fade_in.shape, source.fade_in.curve);
    }
    if (ends(item) - ends(source)).abs() < NEAR {
        (item.fade_out.shape, item.fade_out.curve) = (source.fade_out.shape, source.fade_out.curve);
    }
}

/// `item`, drawn out from `source`, sounding as high as it: one whose rate
/// is its pitch would fall as it's drawn.
pub(crate) fn keep_pitch(item: &mut Item, source: &Item) {
    if !item.preserve_pitch {
        item.preserve_pitch = true;
        item.pitch = (item.pitch + 12.0 * source.rate.log2()).clamp(-item::MAX_PITCH, item::MAX_PITCH);
    }
}

/// `item`, drawn out from `source`, told to turn its phases as the item of `guide` (one
/// track's source lane) playing with its content does: the same track for
/// every mic, so their phases stay as they were to one another. Nothing
/// there (or not audio, or stretched by markers of its own, so that its
/// content isn't where its offset says): it goes by itself.
pub(crate) fn keep_in_phase(item: &mut Item, source: &Item, guide: &[Item]) {
    let at = source.position + (item.offset - source.offset) / source.rate;
    let Some(leads) = guide.iter().find(|lead| lead.position <= at + GRAIN && at < lead.end()) else {
        return;
    };
    // Both at one speed, or there is no one distance between them.
    let marked = !leads.stretch_markers.is_empty() || !source.stretch_markers.is_empty();
    if marked || (leads.rate - source.rate).abs() > GRAIN {
        return;
    }
    let (Some(mut audio), Some(lead)) = (AudioItem::from_data(&item.data), AudioItem::from_data(&leads.data)) else {
        return;
    };
    audio.guide = Some(audio_item::Guide {
        source: lead.source,
        later: leads.content_time(at) - item.offset,
    });
    item.data.extend(audio.to_data());
}

/// Fades brought to fit an item `length` long: neither negative, together
/// no longer than it (both shortened alike, to a hair under it: an item's
/// rule has no room for a rounding over).
#[must_use]
pub fn fitted(fade_in: f64, fade_out: f64, length: f64) -> (Fade, Fade) {
    let (fade_in, fade_out) = (fade_in.max(0.0), fade_out.max(0.0));
    let total = fade_in + fade_out;
    let scale = if total > length && total > 0.0 {
        length / total * (1.0 - 1e-12)
    } else {
        1.0
    };
    (Fade::linear(fade_in * scale), Fade::linear(fade_out * scale))
}

/// `item` trimmed to `start..end` with these fades, in an order `item`'s
/// rule accepts whatever fades it had: fades cleared, trimmed, faded.
#[must_use]
pub fn trimmed(item: &Item, start: f64, end: f64, fade_in: f64, fade_out: f64, new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    // A fresh id gets the part of the recording's fade it plays.
    let (head, tail) = editing::render::partial_fades(item, start - item.position, end - item.position);
    if head || tail {
        return vec![
            ItemAction::RemoveItem { id: item.id },
            part(item, start, end, fade_in, fade_out, new_id),
        ];
    }
    let (fin, fout) = fitted(fade_in, fade_out, end - start);
    vec![
        ItemAction::SetFades {
            id: item.id,
            fade_in: 0.0,
            fade_out: 0.0,
        },
        ItemAction::TrimItem { id: item.id, start, end },
        ItemAction::SetFades {
            id: item.id,
            fade_in: fin.seconds,
            fade_out: fout.seconds,
        },
    ]
}

/// `item`'s part from `start` to `end` as a new item, its content where it
/// was, with these fades.
pub fn part(item: &Item, start: f64, end: f64, fade_in: f64, fade_out: f64, new_id: &mut dyn FnMut() -> ItemId) -> ItemAction {
    let mut rest = item.clone();
    rest.cut_to(start, end);
    rest.id = new_id();
    recording_fades(&mut rest, item, fade_in, fade_out);
    ItemAction::AddItem { item: rest }
}

/// A slice `length` long from `offset` drawn out to `longer`, whatever it
/// takes (`draw_out_reaching`, `stretch.rs:200`): drawn whole no slower
/// than [`STRETCH_LEAST_RATE`], else its far tail slower, else its tail as
/// slow as it takes. None when it has no decay to draw.
#[must_use]
pub fn draw_out(length: f64, offset: f64, longer: f64) -> Option<(f64, Markers)> {
    draw_out_to(length, offset, longer, STRETCH_LEAST_RATE)
        .or_else(|| draw_out_tail(length, offset, longer, TAIL_LEAST_RATE).filter(|(reached, _)| *reached >= longer - 1e-9))
        .or_else(|| draw_out_tail(length, offset, longer, 0.0))
}

/// Drawn whole after its attack, no slower than `least` (`draw_out_to`).
fn draw_out_to(length: f64, offset: f64, longer: f64, least: f64) -> Option<(f64, Markers)> {
    let keep = STRETCH_KEEP.min(length / 2.0);
    let decay = length - keep;
    if longer <= length || decay <= 0.0 || decay / (longer - keep) < least - 1e-9 {
        return None;
    }
    Some((longer, vec![(0.0, offset), (keep, offset + keep), (longer, offset + length)]))
}

/// Attack as it was, body at [`STRETCH_LEAST_RATE`], the far tail slowed
/// down to `least` (none: as slow as it takes) (`draw_out_tail`).
fn draw_out_tail(length: f64, offset: f64, to: f64, least: f64) -> Option<(f64, Markers)> {
    let keep = STRETCH_KEEP.min(length / 2.0);
    let decay = length - keep;
    let body = STRETCH_BODY.min(decay / 2.0);
    let tail = decay - body;
    let body_played = body / STRETCH_LEAST_RATE;
    let farthest = if least > 0.0 {
        keep + body_played + tail / least
    } else {
        f64::INFINITY
    };
    let longer = to.min(farthest);
    if tail <= 0.0 || longer <= keep + body_played + tail {
        return None;
    }
    Some((
        longer,
        vec![
            (0.0, offset),
            (keep, offset + keep),
            (keep + body_played, offset + keep + body),
            (longer, offset + length),
        ],
    ))
}
