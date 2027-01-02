//! What the lanes' canvas (`arrangement-canvas`) paints: each track's lane
//! and each item, by the same pages and fields the view drew them with as
//! DOM, built only when what's drawn changes (never on a scroll or a
//! zoom: the canvas places what it recorded).

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;

use ::theme::look::Look;
use ::theme::pages::Values;
use arrangement_canvas::{Dot, Fill, Follow, Lanes, Layer, Row, Shown};
#[path = "kit_gate.rs"]
mod kit_gate;
use kit_lanes::{LaneRole, is_kit_folder, is_trigger_name, kit_role};
use mixer_view_model::Strip as Track;
use timeline_view_model::{EnvelopeLaneView, ItemPreview, ItemRow as Item, drag::lanes::Depth, kind_lanes};

use crate::arrangement_view::{ArrangeRowKind, LaneBand, Renders, envelope_colour, item_page, item_values};
use timeline_lanes::painted::rgb;

/// A number that differs when any of `parts` does.
fn key_of(parts: impl std::hash::Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The lanes for `tracks` laid out as `plan` says, with `items` on them.
/// `bars` is each bar's start and length, seconds, with its beats.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lanes(
    look: &Look,
    tracks: &[Track],
    heads: &Heads<'_>,
    plan: &[(ArrangeRowKind, f32, f32)],
    items: &[Item],
    spans: &[timeline_view_model::folds::Span],
    previews: &HashMap<std::sync::Arc<str>, ItemPreview>,
    below: &Below<'_>,
    waves: Option<(Stores<'_>, u64)>,
    renders: Option<Rc<Renders>>,
    (items_from, kept, memo): (u64, &std::cell::RefCell<Option<KeptItems>>, &std::cell::RefCell<ShownMemo>),
    given: Option<Drawn>,
) -> Lanes {
    let _span = tracing::info_span!("arrangement.lanes", rows = plan.len(), items = items.len()).entered();
    let mut lanes = Lanes::empty(look.pages.clone());
    lanes.ink = ::theme::pages::paint_of(look.chrome.text);
    let shared = crate::cut_name::shared(tracks);
    // Each track's row, by its index among the tracks.
    let mut row_of = vec![None; tracks.len()];
    // Each row whose take lanes show: how tall each lane is.
    let mut lane_height: HashMap<usize, (f64, f64)> = HashMap::new();
    for (kind, top, height) in plan {
        let i = match *kind {
            ArrangeRowKind::Track(i) => i,
            ArrangeRowKind::EnvelopeLane { track, lane } => {
                if let Some(view) = below.envelopes.get(&tracks[track].guid).and_then(|lanes| lanes.get(lane)) {
                    envelope_row(look, &mut lanes, view, tracks[track].color, (f64::from(*top), f64::from(*height)));
                }
                continue;
            }
        };
        let track = &tracks[i];
        if let Some(envelopes) = below.envelopes.get(&track.guid) {
            for lane in envelopes.iter().filter(|lane| lane.over_media) {
                let tint = envelope_colour(&lane.envelope, look);
                lanes.curves.push(arrangement_canvas::MediaCurve {
                    row: lanes.rows.len(),
                    ink: ::theme::pages::paint_of(tint),
                    points: lane.envelope.curve.clone(),
                });
                let values = Values::new()
                    .color("lane.tint", tint)
                    .flag("point.selected", false)
                    .flag("point.authored", false);
                let key = key_of(values.key());
                for &(at, value) in &lane.envelope.points {
                    lanes.dots.push(Dot {
                        row: lanes.rows.len(),
                        at: f64::from(at),
                        down: (2. + f64::from((1. - value) * (*height - 3.))) / f64::from(*height + 1.),
                        size: (6., 6.),
                        page: "envelope.point",
                        values: values.clone(),
                        key,
                    });
                }
            }
        }
        let own = track.color.map(rgb);
        let takes = below
            .takes
            .iter()
            .find(|(guid, _, _)| *guid == track.guid)
            .map(|(_, lanes, areas)| (lanes, areas));
        let kinds = below.kinds.get(&track.guid);
        let values = Values::new()
            .color("track.color", look.track(own))
            .flag("track.has_color", own.is_some())
            .flag("track.selected", track.selected)
            .color("track.tint", look.track(own))
            .flag("track.mute", track.muted)
            .flag("lane.alt", i % 2 == 1);
        row_of[i] = Some(lanes.rows.len());
        // Its head in the track panel: the pack's page for it, as the panel
        // drew it (its folder depth indents it).
        let collapsed = matches!(track.id, mixer::StripId::Track(id) if heads.folded.contains(&id));
        let renaming = heads
            .renaming
            .filter(|(id, _)| matches!(track.id, mixer::StripId::Track(own) if own == *id))
            .map(|(_, typed)| typed);
        let at = crate::tcp::RowAt {
            rows: heads.rows,
            width: heads.width,
            height: *height,
            depth: heads.depths.get(i).copied().unwrap_or(0),
            selected: track.selected,
            collapsed,
            renaming,
            hover: None,
        };
        let mut head_values = crate::tcp::row_values(look, track, at);
        let places = look
            .pages
            .places(heads.rows.page(), (f64::from(heads.width), f64::from(*height)), &head_values);
        if renaming.is_none()
            && !track.edit_locked
            && track.groups.is_empty()
            && heads.width > 0.0
            && let Some(room) = places.target("name").map(|name| heads.rows.name_room(name.width()))
            && let Some(cut) = crate::cut_name::cut(&track.name, shared[i], room)
        {
            head_values = head_values.text("row.name", &cut);
        }
        // Where its page puts the meter, in the slot's ink.
        let meter = places
            .slots
            .into_iter()
            .find(|(name, _, _)| name == "meter")
            .map(|(_, rect, ink)| arrangement_canvas::MeterSlot {
                rect,
                ink: ink.map_or_else(
                    || ::theme::pages::paint_of(look.chrome.text),
                    |ink| peniko::Color::new([ink.r, ink.g, ink.b, ink.a]),
                ),
                strip: track.guid.clone(),
            });
        let by_height = crate::tcp::ByHeight::of_row(look, track, at.depth, at.width);
        let head = Some(arrangement_canvas::Head {
            strip: Some(track.guid.clone()),
            page: heads.rows.page(),
            key: key_of(head_values.key()),
            values: head_values,
            meter,
            at_height: Some(Arc::new(move |values, height| by_height.put(values, height as f32))),
        });
        // Its take lanes when they're shown, stacked under its head (what
        // plays, at the track's own height: old Studio's lane stack), and
        // its comp's areas on the lanes they take from.
        let mut layers = Vec::new();
        // Or a lane for each kind of item, sharing the row.
        for (n, kind) in kinds.into_iter().flatten().enumerate() {
            let count = kinds.map_or(0, Vec::len);
            let (top, height) = kind_lanes::band(f64::from(*height), count, n);
            let values = Values::new()
                .num("take.index", n as f64)
                .num("take.count", count as f64)
                .flag("take.active", false)
                .color("track.color", look.track(own))
                .flag("track.has_color", own.is_some());
            layers.push(Layer {
                label: kind_lanes::said(kind).to_owned(),
                top,
                height,
                page: "lane.take",
                key: key_of(values.key()),
                values,
            });
        }
        if let Some((order, areas)) = takes {
            let count = order.len();
            let (head, each) = timeline_view_model::drag::lane_stack(f64::from(*height), count);
            lane_height.insert(lanes.rows.len(), (head, each));
            for (n, lane) in order.iter().enumerate() {
                let values = Values::new()
                    .num("take.index", n as f64)
                    .num("take.count", count as f64)
                    .flag("take.active", areas.iter().any(|(lane, ..)| *lane == n))
                    .color("track.color", look.track(own))
                    .flag("track.has_color", own.is_some());
                let label = below
                    .lanes
                    .get(&track.guid)
                    .and_then(|stack| {
                        let original = stack.order.iter().position(|id| id == lane)?;
                        stack.labels.get(original).cloned()
                    })
                    .unwrap_or_default();
                layers.push(Layer {
                    label,
                    top: head + each * n as f64,
                    height: each,
                    page: "lane.take",
                    key: key_of(values.key()),
                    values,
                });
            }
            for (lane, start, end, fades) in areas.iter().copied() {
                let values = Values::new().num("take.index", lane as f64).num("take.count", count as f64);
                let key = key_of((values.key(), start.to_bits(), end.to_bits(), fades.0.to_bits(), fades.1.to_bits()));
                lanes.under.push(Shown {
                    row: lanes.rows.len(),
                    start,
                    length: end - start,
                    page: "comp.area",
                    values,
                    fades,
                    key,
                    fill: None,
                    band: Some((head + each * lane as f64, each)),
                    wave: None,
                    detail: None,
                    run: None,
                    plays: true,
                    look: None,
                    name: Arc::from(""),
                    id: Arc::from(""),
                });
            }
        }
        lanes.rows.push(Row {
            top: f64::from(*top),
            height: f64::from(*height) + 1.0,
            page: "lane.track",
            key: key_of(values.key()),
            values,
            fill: None,
            head,
            layers,
            follow: None,
            scales: true,
        });
    }
    // The panel under the last row, where a double-click adds a track.
    lanes.foot = Some(arrangement_canvas::Head {
        strip: None,
        page: "tcp.empty",
        values: Values::new(),
        key: 0,
        meter: None,
        at_height: None,
    });
    lanes.under.sort_by(|a, b| a.row.cmp(&b.row).then(a.start.total_cmp(&b.start)));
    for item in items.iter().filter(|item| !item.take_marks.is_empty()) {
        let marks = item.take_marks.clone();
        let accent = ::theme::pages::paint_of(look.chrome.accent);
        lanes.overlays.insert(
            item.guid.clone(),
            Arc::new(move |canvas, at, rect, camera| {
                take_marks(canvas, at, rect, camera, &marks, accent);
            }),
        );
    }
    // The hits, on the rows of their tracks shown, in their drum's ink.
    {
        let kit = look.hues.kit.map(::theme::pages::paint_of);
        let other = ::theme::pages::paint_of(look.chrome.text);
        let row_by_guid: HashMap<&str, usize> = tracks
            .iter()
            .enumerate()
            .filter_map(|(i, track)| Some((track.guid.as_str(), row_of[i]?)))
            .collect();
        lanes.hit_strips = below
            .strips
            .iter()
            .filter_map(|strip| {
                let row = *row_by_guid.get(mixer_view_model::guid_of(mixer::StripId::Track(strip.track)).as_str())?;
                Some(arrangement_canvas::HitStrip {
                    row,
                    start: strip.start,
                    end: strip.end,
                    rate: strip.rate,
                    warn: strip.warn,
                })
            })
            .collect();
        let ink_of = |class: &str| match kit_lanes::folder_role(class) {
            Some(LaneRole::Kick) => kit[0],
            Some(LaneRole::Snare) => kit[1],
            Some(LaneRole::Toms) => kit[2],
            Some(LaneRole::Other) | None => other,
        };
        let mut hits: Vec<arrangement_canvas::Hit> = below
            .hits
            .iter()
            .filter_map(|mark| {
                let row = *row_by_guid.get(mixer_view_model::guid_of(mixer::StripId::Track(mark.track)).as_str())?;
                let ink = ink_of(&mark.class);
                let selected = below.selected_hits.is_some_and(|selection| selection.contains(mark));
                Some(arrangement_canvas::Hit {
                    row,
                    at: mark.at,
                    band: lane_height.get(&row).map(|(head, _)| (0., *head)),
                    quiet: false,
                    ink,
                    auto: mark.auto,
                    hand: mark.hand,
                    quantized: mark.quantized,
                    unsure: mark.unsure,
                    selected: selected.then(|| ::theme::pages::paint_of(look.chrome.accent)),
                    ghost: mark.ghost,
                    // Said of the hits being looked at, and of those a hand
                    // set: the others stay a plain line.
                    strength: mark
                        .strength
                        .filter(|strength| selected || strength.set)
                        .map(|strength| f64::from(strength.plays) / 127.0),
                })
            })
            .collect();
        for (guid, order, _) in below.takes {
            let Some(&row) = row_by_guid.get(guid.as_str()) else {
                continue;
            };
            let Some(&(head, each)) = lane_height.get(&row) else {
                continue;
            };
            let Some(track) = below.lanes.get(guid) else {
                continue;
            };
            let rows: Vec<_> = track.order.iter().map(|id| order.iter().position(|own| own == id)).collect();
            hits.extend(track.hits.iter().filter_map(|hit| {
                Some(arrangement_canvas::Hit {
                    row,
                    at: hit.at,
                    band: Some((head + each * rows[hit.lane]? as f64, each)),
                    quiet: !hit.active,
                    ink: ink_of(hit.class.as_str()),
                    auto: true,
                    hand: false,
                    quantized: false,
                    unsure: false,
                    selected: None,
                    ghost: hit.ghost,
                    strength: None,
                })
            }));
        }
        hits.sort_by(|a, b| a.row.cmp(&b.row).then(a.at.total_cmp(&b.at)));
        lanes.hits = Arc::new(hits);
    }
    // The items and their runs, as they were when nothing they're drawn
    // from has changed (`items_from`: the items, previews and lanes; and
    // here the rows they're on, the tracks' colours, the peaks): a track
    // soloed builds its rows again, never 25,000 items.
    let version = waves.map_or(0, |(_, version)| version);
    let row_heights = row_heights(tracks.len(), plan);
    let drawn_from = {
        let mut heights: Vec<(usize, u64, u64)> = lane_height
            .iter()
            .map(|(row, (head, each))| (*row, head.to_bits(), each.to_bits()))
            .collect();
        heights.sort_unstable();
        let colours: Vec<(&str, Option<u32>)> = tracks.iter().map(|track| (track.guid.as_str(), track.color)).collect();
        // A row with a lane for each kind splits its own height.
        let split: Vec<u32> = tracks
            .iter()
            .zip(&row_heights)
            .filter(|(track, _)| below.kinds.contains_key(&track.guid))
            .map(|(_, height)| height.to_bits())
            .collect();
        key_of((items_from, &row_of, heights, split, colours, version))
    };
    if let Some((was, items, runs)) = kept.borrow().as_ref()
        && *was == drawn_from
    {
        (lanes.items, lanes.runs) = (items.clone(), runs.clone());
        return lanes;
    }
    let (drawn, runs) = match given {
        Some(given) => given,
        None => draw_items(
            &ItemsFrom {
                look,
                tracks,
                row_of: &row_of,
                lane_height: &lane_height,
                heights: &row_heights,
                items,
                spans,
                previews,
                below,
                waves,
                renders,
            },
            memo,
        ),
    };
    (lanes.items, lanes.runs) = (drawn, runs);
    *kept.borrow_mut() = Some((drawn_from, lanes.items.clone(), lanes.runs.clone()));
    lanes
}

/// Each track's row, and each take-lane row's head and lane heights.
pub(crate) type RowIndex = (Vec<Option<usize>>, HashMap<usize, (f64, f64)>);

/// Every item drawn, in drawing order, and their runs.
pub(crate) type Drawn = (Arc<Vec<Shown>>, Arc<Vec<arrangement_canvas::Run>>);

/// Each track's row (by its index among the tracks) and each row whose take
/// lanes show, its head's and each lane's height: where `plan` puts items
/// (as [`lanes`] lays its rows: an envelope lane a row of its own).
pub(crate) fn row_index(
    tracks: &[Track],
    plan: &[(ArrangeRowKind, f32, f32)],
    envelopes: &HashMap<String, Vec<EnvelopeLaneView>>,
    takes: &[LaneBand],
) -> RowIndex {
    let (mut row_of, mut lane_height, mut rows) = (vec![None; tracks.len()], HashMap::new(), 0usize);
    for (kind, _, height) in plan {
        match *kind {
            ArrangeRowKind::EnvelopeLane { track, lane } => {
                if envelopes.get(&tracks[track].guid).is_some_and(|lanes| lanes.get(lane).is_some()) {
                    rows += 1;
                }
            }
            ArrangeRowKind::Track(i) => {
                row_of[i] = Some(rows);
                if let Some((_, order, _)) = takes.iter().find(|(guid, _, _)| *guid == tracks[i].guid) {
                    lane_height.insert(rows, timeline_view_model::drag::lane_stack(f64::from(*height), order.len()));
                }
                rows += 1;
            }
        }
    }
    (row_of, lane_height)
}

/// Each track's row's height in `plan`, by its index among the `count` tracks.
pub(crate) fn row_heights(count: usize, plan: &[(ArrangeRowKind, f32, f32)]) -> Vec<f32> {
    let mut heights = vec![0.0; count];
    for (kind, _, height) in plan {
        if let ArrangeRowKind::Track(i) = *kind {
            heights[i] = *height;
        }
    }
    heights
}

/// What items are drawn from: the look, the tracks and the rows they're
/// on, the items, the folders' spans, the previews, what's drawn below
/// them, where waveforms come from. All of it `Send`: a build can be made
/// on a thread of its own ([`crate::builder`]).
pub(crate) struct ItemsFrom<'a> {
    pub look: &'a Look,
    pub tracks: &'a [Track],
    pub row_of: &'a [Option<usize>],
    pub lane_height: &'a HashMap<usize, (f64, f64)>,
    /// Each track's row's height, by its index among the tracks.
    pub heights: &'a [f32],
    pub items: &'a [Item],
    pub spans: &'a [timeline_view_model::folds::Span],
    pub previews: &'a HashMap<std::sync::Arc<str>, ItemPreview>,
    pub below: &'a Below<'a>,
    pub waves: Option<(Stores<'a>, u64)>,
    pub renders: Option<Rc<Renders>>,
}

/// Every item drawn (each kept from `memo` when nothing it's drawn from
/// changed), in drawing order, and their runs.
pub(crate) fn draw_items(from: &ItemsFrom<'_>, memo: &std::cell::RefCell<ShownMemo>) -> Drawn {
    let _span = tracing::info_span!("arrangement.items", items = from.items.len()).entered();
    let ItemsFrom {
        look,
        tracks,
        row_of,
        lane_height,
        heights,
        items,
        spans,
        previews,
        below,
        waves,
        ref renders,
    } = *from;
    let version = waves.map_or(0, |(_, version)| version);
    // Each with whether it's muted: a muted item is drawn under what's heard.
    let mut shown_items: Vec<(bool, Shown)> = Vec::with_capacity(items.len());
    let index: rustc_hash::FxHashMap<&str, usize> = tracks.iter().enumerate().map(|(i, track)| (track.guid.as_str(), i)).collect();
    // The real items by id: what a shut folder's spans are made of.
    let project_items = ById::of(items);
    let waves = waves.map(|(waves, _)| waves);
    let kit = look.hues.kit.map(::theme::pages::paint_of);
    // Each file's availability and peaks, asked once a build: a service
    // call is a span (every one printed and exported), and 25,000 items
    // play from a few hundred files.
    let mut offline_of: HashMap<media::MediaId, bool> = HashMap::new();
    let mut peaks_of: HashMap<media::MediaId, Option<Arc<media::MediaPeaks>>> = HashMap::new();
    let (mut was, mut memo_now) = (
        std::mem::take(&mut *memo.borrow_mut()),
        ShownMemo {
            items: rustc_hash::FxHashMap::with_capacity_and_hasher(items.len(), rustc_hash::FxBuildHasher),
            scales: HashMap::new(),
        },
    );
    // What a shut folder's waveforms are drawn from, as a number.
    let folder_key = |folder: track::TrackId| {
        let (serials, around) = below.folders?;
        Some(key_of((serials.get(&folder)?, around, version)))
    };
    let look_key = std::ptr::from_ref(look) as usize;
    let mut peaks_for = |waves: Stores<'_>, media: &media::MediaId| match peaks_of.get(media) {
        Some(held) => held.clone(),
        None => peaks_of
            .entry(media.clone())
            .or_insert_with(|| media::PeakStore::peaks(&**waves.store, media.clone()))
            .clone(),
    };
    // Measure once across the folder, including passes outside the viewport.
    // Only the drawing scale changes. Playback and item gains are untouched.
    let mut folder_peak: HashMap<_, Vec<f32>> = HashMap::new();
    if let Some(waves) = waves {
        let mut sources = std::collections::HashSet::new();
        let kept = |folder: track::TrackId| was.scales.get(&folder).filter(|(key, _)| Some(*key) == folder_key(folder));
        for span in spans.iter().filter(|span| span.lane.is_some() && kept(span.folder).is_none()) {
            for item in folder_sources(span, &project_items, below.roles) {
                let Some(media) = item.media.as_ref() else { continue };
                if !sources.insert((span.folder, media)) {
                    continue;
                }
                let Some(peaks) = peaks_for(waves, media) else { continue };
                let Some(level) = folder_level(&peaks) else { continue };
                folder_peak.entry(span.folder).or_default().extend(
                    level
                        .pairs
                        .iter()
                        .map(|(high, low)| high.abs().max(low.abs()) * item.level.gain.abs() as f32),
                );
            }
        }
    }
    let mut scales: HashMap<track::TrackId, f64> = folder_peak
        .into_iter()
        .map(|(folder, mut peaks)| (folder, folder_scale(&mut peaks)))
        .collect();
    for (folder, (key, scale)) in was.scales.drain() {
        if folder_key(folder) == Some(key) {
            scales.entry(folder).or_insert(scale);
        }
    }
    memo_now.scales = scales
        .iter()
        .filter_map(|(folder, scale)| Some((*folder, (folder_key(*folder)?, *scale))))
        .collect();
    let mut gates = kit_gate::Gates::default();
    // Where each track with a muted clip is heard: what's under that has no
    // name of its own to show through.
    let muted: std::collections::HashSet<&str> = items.iter().filter(|item| item.muted).map(|item| &*item.track_guid).collect();
    let mut heard: HashMap<&str, Vec<(f64, f64)>> = HashMap::new();
    for item in items
        .iter()
        .filter(|item| !muted.is_empty() && !item.muted && muted.contains(&*item.track_guid))
    {
        // Of its take lanes, only what plays lies over the rest.
        let plays = item
            .lane
            .zip(below.lanes.get(&*item.track_guid))
            .is_none_or(|(lane, lanes)| lanes.plays.contains(&lane));
        if plays {
            let start = item.position.as_seconds();
            heard
                .entry(&*item.track_guid)
                .or_default()
                .push((start, start + item.length.as_seconds()));
        }
    }
    let heard: HashMap<&str, timeline_view_model::cover::Heard> = heard
        .into_iter()
        .map(|(track, clips)| (track, clips.into_iter().collect()))
        .collect();
    // Folded rows are appended in span order. Advance before any culling.
    let mut folded = spans.iter();
    for item in items {
        let span = (&*item.kind == "folder").then(|| folded.next()).flatten();
        let Some(row) = index.get(&*item.track_guid).and_then(|i| row_of[*i]) else {
            continue;
        };
        // On a track with lanes: in its lane's band when they show; when
        // they don't, only what plays (old Studio drew the sounding lane).
        // (In its lane, in its take's colour, faint where it doesn't play;
        // and what plays again in the head over the lanes.)
        let (mut band, mut sounds, mut in_lane) = (None, true, None);
        if let (Some(lane), Some(stack)) = (item.lane, below.lanes.get(&*item.track_guid)) {
            sounds = stack.sounds(lane, item);
            match lane_height.get(&row) {
                Some((head, each)) => {
                    let place = below
                        .takes
                        .iter()
                        .find(|(guid, ..)| guid == &*item.track_guid)
                        .and_then(|(_, order, _)| order.iter().position(|own| *own == lane));
                    match place {
                        Some(n) => {
                            band = Some((head + each * n as f64 + 1.0, (each - 2.0).max(1.0)));
                            in_lane = Some((n, *head));
                        }
                        None if !sounds => continue,
                        // Its lane is put away and it plays: in the head alone.
                        None => band = Some((1.0, (head - 3.0).max(1.0))),
                    }
                }
                None if !sounds => continue,
                None => {}
            }
        }
        // What's on no lane (a print, a folder's row) is in the head: the
        // lanes under it are the takes' own.
        if item.lane.is_none()
            && let Some((head, _)) = lane_height.get(&row)
        {
            band = Some((1.0, (head - 3.0).max(1.0)));
        }
        let kinds = index
            .get(&*item.track_guid)
            .and_then(|i| Some((*i, below.kinds.get(&*item.track_guid)?)));
        if let Some((i, kinds)) = kinds
            && let Some(n) = kinds.iter().position(|kind| **kind == *item.kind)
        {
            let (top, each) = kind_lanes::band(f64::from(heights[i]), kinds.len(), n);
            band = Some((top + 1.0, (each - 2.0).max(1.0)));
        }
        let covered = kinds.is_none()
            && item.muted
            && heard.get(&*item.track_guid).is_some_and(|heard| {
                let start = item.position.as_seconds();
                heard.over_name(start, start + item.length.as_seconds())
            });
        let colour = item.color.or_else(|| index.get(&*item.track_guid).and_then(|i| tracks[*i].color));
        // Offline: its media isn't here and there's nothing of it to draw.
        // Peaks the session carries draw as a waveform (the golden session
        // with no audio on the machine).
        let offline = waves
            .and_then(|waves| {
                let media = item.media.as_ref()?;
                let store = waves.media?;
                let missing = match offline_of.get(media) {
                    Some(missing) => *missing,
                    None => *offline_of
                        .entry(media.clone())
                        .or_insert_with(|| media::MediaStore::availability(&**store, media.clone()) == media::Availability::Offline),
                };
                Some(missing && peaks_for(waves, media).is_none())
            })
            .unwrap_or(false);
        // Its own file's peaks, by which they are (the item kept holds its
        // waveform, which holds them, so another's never have their address): one file's landing
        // draws that file's items again, not every item in the song.
        let own_peaks = waves
            .zip(item.media.as_ref())
            .and_then(|(waves, media)| peaks_for(waves, media))
            .map_or(0, |peaks| Arc::as_ptr(&peaks) as usize);
        // Drawn as last time when nothing it's drawn from changed.
        // (A shut folder's row: while nothing in it changed.)
        let folded = span.map(|span| folder_key(span.folder));
        let drawn_from = (folded != Some(None) && (span.is_some() || &*item.kind != "folder")).then(|| {
            key_of((
                folded,
                (
                    &item.guid,
                    &item.track_guid,
                    item.position.as_seconds().to_bits(),
                    item.length.as_seconds().to_bits(),
                    &item.label,
                    (item.muted, covered),
                    item.selected,
                    &item.kind,
                ),
                (
                    &item.media,
                    item.offset.as_seconds().to_bits(),
                    item.rate.to_bits(),
                    item.fade_in.to_bits(),
                    (item.level.key(), waves.map_or(0, |w| w.scale.to_bits())),
                    item.lane.map(|lane| lane.0),
                    (item.looped, item.warp.as_ref().map(|warp| key_of(format!("{warp:?}")))),
                ),
                (
                    row,
                    band.map(|(a, b)| (a.to_bits(), b.to_bits())),
                    sounds,
                    in_lane.map(|(n, head)| (n, head.to_bits())),
                    passages_key(item, below),
                    colour,
                    offline,
                ),
                (
                    below.fields.get(&*item.guid),
                    below.tempo,
                    below.faces.get(&*item.guid),
                    own_peaks,
                    look_key,
                    below.concert,
                    below.pictures.map(|(_, (_, show))| *show),
                ),
            ))
        });
        if let Some(key) = drawn_from
            && let Some((kept_key, shown)) = was.items.remove(&*item.guid)
            && kept_key == key
        {
            shown_items.extend(shown.iter().map(|shown| (item.muted, shown.clone())));
            memo_now.items.insert(item.guid.clone(), (key, shown));
            continue;
        }
        let mut mine: Vec<Shown> = Vec::with_capacity(2);
        let values = item_values(look, item, colour, offline, 1.0);
        let preview = previews.get(&*item.guid).cloned();
        let mut wave: Option<Arc<dyn arrangement_canvas::Wave>> = None;
        // A MIDI item that can be engraved: its staff, by the zoom (#1139),
        // the music in its track's colour (the look's ink with none).
        let mut detail: Option<Arc<dyn arrangement_canvas::Detail>> = match &preview {
            Some(ItemPreview::Score(score)) => {
                // A dark track colour lifted toward white until it reads on the staff's ground.
                let notes = colour.map_or(look.items.score_ink, |c| {
                    let (own, white) = (
                        look.track(Some(rgb(c))),
                        ::theme::look::Color::hex("#ffffff").unwrap_or(look.items.score_ink),
                    );
                    let mut t = 0.2;
                    while own.mix(white, t).luminance() < 0.45 && t < 0.75 {
                        t += 0.05;
                    }
                    own.mix(white, t)
                });
                let inks = score_items::Inks {
                    notes: ::theme::pages::paint_of(notes),
                    staff: ::theme::pages::paint_of(look.items.score_staff),
                };
                Some(Arc::new(crate::score::ScoreDetail::new(
                    score.clone(),
                    (inks, ::theme::pages::paint_of(look.items.score_paper)),
                    (item.length.as_seconds(), below.concert),
                )))
            }
            _ => None,
        };
        let (fill, content): (Option<Fill>, u64) = match (preview, waves.zip(item.media.as_ref())) {
            (Some(preview), _) => {
                let length = item.length.as_seconds();
                let content = key_of(format!("{preview:?}"));
                (
                    Some(Arc::new(
                        move |canvas: &mut dyn ::theme::pages::Canvas, slot: &::theme::pages::SlotAt<'_>| match (slot.name, &preview) {
                            ("notes", ItemPreview::Notes(notes)) => crate::slots::notes(canvas, slot, notes, length as f32),
                            ("notes", ItemPreview::Score(score)) => crate::slots::notes(canvas, slot, &score.notes, length as f32),
                            ("swatches", ItemPreview::Lights(lights)) => {
                                lighting_lane::paint_clips(canvas, slot, lights, (slot.rect.width() / length.max(f64::EPSILON)) as f32)
                            }
                            ("peaks", ItemPreview::Waveform(amps)) => timeline_lanes::slots::waveform(canvas, slot, amps),
                            _ => {}
                        },
                    )),
                    content,
                )
            }
            (None, Some((waves, media))) => match peaks_for(waves, media) {
                Some(peaks) => {
                    // Its waveform, handed to the canvas, which keeps it a
                    // level and a chunk at a time (counted for whoever watches).
                    if let Some(renders) = &renders {
                        renders.waveforms.set(renders.waveforms.get() + 1);
                    }
                    wave = Some(crate::levelled::levelled(
                        Arc::new(timeline_lanes::waveform::PeaksWave {
                            peaks,
                            warp: item.plays(),
                            looped: item.looped,
                            length: item.length.as_seconds(),
                        }),
                        timeline_view_model::level::Level {
                            gain: item.level.gain * waves.scale,
                            ..item.level
                        },
                        item.warp
                            .as_ref()
                            .map_or_else(Vec::new, |warp| crate::levelled::pins(warp, item.length.as_seconds())),
                    ));
                    (None, version)
                }
                None => (None, 0),
            },
            (None, None) if &*item.kind == "folder" => {
                wave = span.and_then(|span| {
                    folded_wave(
                        item,
                        span,
                        &project_items,
                        waves.map(|mut waves| {
                            if let Some(&scale) = scales.get(&span.folder) {
                                waves.scale *= scale;
                            }
                            waves
                        }),
                        &mut peaks_for,
                        (&mut gates, below.hits, below.lanes.get(&*item.track_guid)),
                        (below.roles, kit),
                    )
                });
                (None, wave.as_ref().map_or(0, |wave| wave.key()) ^ version)
            }
            (None, None) => (None, 0),
        };
        // A lighting item's colour strip (#1144), from the host's maker:
        // in its swatches' slot, the swatches drawn until its tiles are made.
        if let (Some(ItemPreview::Lights(lights)), Some((pictures, (show, show_key)))) = (previews.get(&*item.guid), below.pictures) {
            let item_key = key_of((&item.guid, below.fields.get(&*item.guid), below.faces.get(&*item.guid)));
            if let Some(arrangement_canvas::Picture::Strip(tiles, apart)) = (pictures.0)(show.clone(), item.id, (*show_key, item_key)) {
                let picture = arrangement_canvas::PictureDetail::new("swatches", tiles, item.length.as_seconds(), fill.clone());
                detail = Some(Arc::new(picture.with_layers(lighting_layers(lights, &apart))));
            }
        }
        // A video's or an image's stills, in its frames' slot.
        if matches!(&*item.kind, "video" | "image")
            && let Some((pictures, (show, show_key))) = below.pictures
        {
            let item_key = key_of((&item.guid, below.fields.get(&*item.guid)));
            if let Some(arrangement_canvas::Picture::Film(film)) = (pictures.0)(show.clone(), item.id, (*show_key, item_key)) {
                detail = Some(Arc::new(arrangement_canvas::FilmDetail::new(
                    "frames",
                    film,
                    item.length.as_seconds(),
                )));
            }
        }
        let scored = matches!(previews.get(&*item.guid), Some(ItemPreview::Score(_)));
        let page = if scored {
            "item.score"
        } else {
            item_page(&item.kind, item.media.is_some())
        };
        // Drawn as one with its neighbours when they're narrow: items drawn
        // alike (an item whose slots its own fill draws never joins).
        // (A folder's item never: its drums are drawn apart.)
        // (Items in a take lane, by their lane and whether they play.)
        let lane_key = in_lane.map(|(n, _)| (n, sounds));
        let run = (fill.is_none() && &*item.kind != "folder")
            .then(|| key_of((page, &item.label, colour, item.selected, item.muted, offline, &item.kind, lane_key)));
        // Alike apart from its name, size and fades (whether it has any):
        // drawn from a page fitted once for all of them.
        let labelled = item.label.as_deref().is_some_and(|label| !label.is_empty());
        let alike = |lane_key: Option<(usize, bool)>| {
            fill.is_none().then(|| {
                key_of((
                    page,
                    colour,
                    item.selected,
                    item.muted,
                    offline,
                    &item.kind,
                    labelled,
                    item.fade_in > 0.0,
                    item.fade_out > 0.0,
                    lane_key,
                ))
            })
        };
        let name: Arc<str> = item.label.clone().unwrap_or_default();
        let shown = |values: Values, band: Option<(f64, f64)>, plays: bool, (run, look): (Option<u64>, Option<u64>)| Shown {
            row,
            start: item.position.as_seconds(),
            length: item.length.as_seconds(),
            page,
            key: key_of((&item.guid, values.key(), content)),
            fades: (item.fade_in, item.fade_out),
            values,
            fill: fill.clone(),
            band,
            wave: wave.clone(),
            detail: detail.clone(),
            run,
            plays,
            look,
            name: name.clone(),
            id: Arc::from(&*item.guid),
        };
        match in_lane {
            Some((n, head)) => {
                // In its lane, in its take's colour (faint where it doesn't
                // play); drawn only while the lanes are tall enough to read.
                let take = look.tracks.palette[(n * 5 + 3) % look.tracks.palette.len()];
                let own = values
                    .clone()
                    .color("item.color", take)
                    .flag("item.muted", item.muted || !sounds)
                    .flag("item.in_lane", true);
                // The pinned label leaves the whole lane height for the waveform.
                let own = if span.is_some() { own.flag("item.labelled", false) } else { own };
                mine.push(shown(own, band, false, (run, alike(lane_key))));
                // What plays, again in the head over the lanes (alone, at
                // the row's height, when the lanes are too thin to read).
                if sounds {
                    let run = (fill.is_none() && &*item.kind != "folder")
                        .then(|| key_of((page, &item.label, colour, item.selected, item.muted, offline, &item.kind)));
                    mine.push(shown(values, Some((1.0, (head - 3.0).max(1.0))), true, (run, alike(None))));
                }
            }
            // Under what's heard: no name of its own, so not drawn from a
            // page shared with those that have one.
            None if covered => {
                let mut under = shown(values.text("item.name", ""), band, sounds, (None, None));
                under.name = Arc::default();
                mine.push(under);
            }
            None => mine.push(shown(values, band, sounds, (run, alike(None)))),
        }
        // A lane can play in several disjoint passages. Draw only those
        // slices in the comp head while retaining the whole source below.
        if let Some(lane) = item.lane
            && let Some(stack) = below.lanes.get(&*item.track_guid)
            && !stack.comp.is_empty()
            // (What draws itself into its whole box, notes or tiles, stays whole.)
            && mine.last().is_some_and(|shown| shown.plays && shown.fill.is_none() && shown.detail.is_none())
            && let Some(head) = mine.pop()
        {
            for area in stack.comp.iter().filter(|area| area.lane == lane) {
                let start = head.start.max(area.start);
                let end = (head.start + head.length).min(area.end);
                if end <= start {
                    continue;
                }
                let mut part = head.clone();
                part.start = start;
                part.length = end - start;
                part.fades = (area.fade_in, area.fade_out);
                part.key = key_of((head.key, start.to_bits(), end.to_bits()));
                part.wave = head.wave.as_ref().map(|wave| passage(wave, start - head.start, part.length));
                mine.push(part);
            }
        }
        shown_items.extend(mine.iter().map(|shown| (item.muted, shown.clone())));
        if let Some(key) = drawn_from {
            memo_now.items.insert(item.guid.clone(), (key, mine));
        }
    }
    *memo.borrow_mut() = memo_now;
    // By row, then band (a take lane's items together, so narrow ones join
    // as runs), then as they lie over each other: by start, the muted under.
    let band_top = |shown: &Shown| shown.band.map_or(-1.0, |(top, _)| top);
    let depth = |(muted, shown): &(bool, Shown)| Depth {
        in_band: false,
        muted: *muted,
        start: shown.start,
    };
    shown_items.sort_by(|a, b| {
        a.1.row
            .cmp(&b.1.row)
            .then(band_top(&a.1).total_cmp(&band_top(&b.1)))
            .then(depth(a).against(depth(b)))
    });
    let mut lanes = Lanes::empty(look.pages.clone());
    lanes.items = Arc::new(shown_items.into_iter().map(|(_, shown)| shown).collect());
    lanes.join_runs();
    (lanes.items, lanes.runs)
}

/// The passages its track's comp takes from `item`'s lane, as a number:
/// what plays of it is drawn as those.
fn passages_key(item: &Item, below: &Below<'_>) -> Option<u64> {
    let (lane, stack) = (item.lane?, below.lanes.get(&*item.track_guid)?);
    let taken = stack.comp.iter().filter(|area| area.lane == lane);
    let bits = |area: &comping::Area| [area.start, area.end, area.fade_in, area.fade_out].map(f64::to_bits);
    Some(key_of(taken.map(bits).collect::<Vec<_>>()))
}

fn passage(wave: &Arc<dyn arrangement_canvas::Wave>, offset: f64, length: f64) -> Arc<dyn arrangement_canvas::Wave> {
    use arrangement_canvas::{Joined, Layered, Wave};
    let slice = |wave: &Arc<dyn Wave>| -> Arc<dyn Wave> { Arc::new(Joined::new(vec![(-offset, wave.clone())], length)) };
    match wave.layers() {
        Some([left, right]) if wave.stereo() => Arc::new(Layered::sides(slice(&left.0), slice(&right.0), length)),
        Some(layers) => Arc::new(Layered::new(
            layers.iter().map(|(layer, ink)| (slice(layer), *ink)).collect(),
            length,
        )),
        None => slice(wave),
    }
}

/// The items and runs a lanes build made, and what they were drawn from.
pub(crate) type KeptItems = (u64, Arc<Vec<Shown>>, Arc<Vec<arrangement_canvas::Run>>);

/// A track's take lanes: all of them, top first, and those that play (the
/// lane chosen, or the lanes the chosen comp takes from; every lane when
/// nothing is chosen).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrackLanes {
    pub hits: Vec<timeline_view_model::hits::TakeHit>,
    pub labels: Vec<String>,
    pub order: Vec<comping::LaneId>,
    pub plays: Vec<comping::LaneId>,
    pub comp: Vec<comping::Area>,
}

impl TrackLanes {
    /// Whether any of `item`, on `lane`, is heard: its lane plays, and a
    /// comp takes a passage from it, not only from its lane elsewhere.
    fn sounds(&self, lane: comping::LaneId, item: &Item) -> bool {
        let (start, end) = (item.position.as_seconds(), item.position.as_seconds() + item.length.as_seconds());
        let taken = |area: &comping::Area| area.lane == lane && area.start < end && start < area.end;
        self.plays.contains(&lane) && (self.comp.is_empty() || self.comp.iter().any(taken))
    }
}

/// Each track with take lanes, by its guid.
pub(crate) fn track_lanes(
    project: &project::ProjectState,
    shut: &[track::TrackId],
    open: &[track::TrackId],
    memo: &timeline_view_model::ItemsMemo,
) -> HashMap<String, TrackLanes> {
    project
        .tracks
        .all()
        .iter()
        .filter_map(|track| {
            let source = memo.lanes_from(track.id);
            let comping = project.compings.get(project::lanes::Owner::Track(source))?;
            let order: Vec<comping::LaneId> = comping.lanes().iter().map(|lane| lane.id).collect();
            if order.is_empty() {
                return None;
            }
            let plays = match comping.active() {
                Some(comping::Choice::Lane(lane)) => vec![lane],
                Some(comping::Choice::Comp(comp)) => comping
                    .comp(comp)
                    .map(|comp| comp.areas.iter().map(|area| area.lane).collect())
                    .unwrap_or_default(),
                None => order.clone(),
            };
            Some((
                mixer_view_model::guid_of(mixer::StripId::Track(track.id)),
                TrackLanes {
                    labels: if open.contains(&track.id) && shut.contains(&track.id) {
                        order
                            .iter()
                            .enumerate()
                            .map(|(i, lane)| {
                                let rating = project
                                    .items
                                    .on(source)
                                    .filter(|item| item.lane == Some(*lane))
                                    .find_map(timeline_view_model::rating_of);
                                let name = &comping.lanes()[i].name;
                                let number = if name.parse::<u64>().is_ok() {
                                    format!("T{name}")
                                } else if matches!(name.as_str(), "Source" | "COMP" | "EDIT" | "Edit")
                                    || name.strip_prefix('C').is_some_and(|n| n.parse::<u64>().is_ok())
                                {
                                    name.clone()
                                } else {
                                    format!("T{}", i + 1)
                                };
                                match rating {
                                    Some(item::Rating::Up(n)) => format!("{number}  {n}/5"),
                                    Some(item::Rating::Down) => format!("{number}  x"),
                                    None => number,
                                }
                            })
                            .collect()
                    } else {
                        Vec::new()
                    },
                    order,
                    plays,
                    hits: if open.contains(&track.id) {
                        timeline_view_model::hits::take_hits(project, track.id, comping)
                    } else {
                        Vec::new()
                    },
                    comp: comping.active_comp().map(|comp| comp.areas.clone()).unwrap_or_default(),
                },
            ))
        })
        .collect()
}

/// Where an item's waveform and whether its media is here are read from.
#[derive(Clone, Copy)]
pub struct Stores<'a> {
    pub scale: f64,
    pub store: &'a media::PeakStoreRef,
    pub media: Option<&'a media::MediaStoreRef>,
}

/// What's drawn on the rows besides their grounds and items.
pub(crate) struct Below<'a> {
    /// Each shut folder's serial, and a number for what else its waveforms
    /// are drawn by (the drums, the hits, the lanes): a folder's drawn as last
    /// time while neither changed. None: drawn each time.
    pub folders: Option<(&'a rustc_hash::FxHashMap<track::TrackId, u64>, u64)>,
    /// Each track whose take lanes show: its guid, how many lanes, and its
    /// comp's areas (lane index, start, end in seconds).
    pub takes: &'a [LaneBand],
    /// Each track's envelope lanes, by its guid.
    pub envelopes: &'a HashMap<String, Vec<EnvelopeLaneView>>,
    /// Each track's take lanes, by its guid: which an item is drawn on.
    pub lanes: &'a HashMap<String, TrackLanes>,
    /// Each track with a lane for each kind of item, by its guid.
    pub kinds: &'a HashMap<String, Vec<String>>,
    /// Each track's drum, by its guid ([`roles`]).
    pub roles: &'a HashMap<String, FolderRole>,
    /// The hits, on their tracks (and the folders over them).
    pub hits: &'a Arc<Vec<timeline_view_model::hits::HitMark>>,
    pub strips: &'a [timeline_view_model::hits::Strip],
    pub selected_hits: Option<&'a timeline_view_model::hits::Selection>,
    /// Each item's fields' serial, by its guid
    /// ([`timeline_view_model::ItemsMemo::serials`]), and the tempo map's
    /// key: what an item drew from that its row doesn't say.
    pub fields: &'a HashMap<std::sync::Arc<str>, u64>,
    pub tempo: u64,
    /// Each lighting item's face's key, by its guid: what it draws from the
    /// show (its scenes' names and colours) besides its own fields.
    pub faces: &'a HashMap<std::sync::Arc<str>, u64>,
    /// Where lighting items' pictures come from, and the show they're
    /// drawn from with its key: none without the host's maker or lighting.
    pub pictures: Option<(&'a crate::arrangement_view::ItemPictures, &'a (Arc<project::ProjectState>, u64))>,
    /// Transposing parts at concert pitch (the window's view).
    pub concert: bool,
}

/// What each item was drawn as last time, by its guid, and the key of
/// what it was drawn from: drawn again only when that changed.
#[derive(Default)]
pub(crate) struct ShownMemo {
    items: rustc_hash::FxHashMap<std::sync::Arc<str>, (u64, Vec<Shown>)>,
    /// How much each shut folder's waveforms are drawn up by, and the key of
    /// what it was measured from.
    scales: HashMap<track::TrackId, (u64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FolderRole {
    Drum(LaneRole),
    Trigger,
    Left,
    Right,
}

/// Each of `project`'s tracks' drums, by its guid (old Studio's kit roles):
/// its folders, nearest first, before its own name.
pub(crate) fn roles(project: &project::ProjectState) -> HashMap<String, FolderRole> {
    let all = project.tracks.all();
    all.iter()
        .filter_map(|track| {
            let mut folders: Vec<&str> = Vec::new();
            let mut at = track.parent;
            for _ in 0..64 {
                let Some(parent) = at.and_then(|id| project.tracks.get(id)) else {
                    break;
                };
                folders.push(&parent.name);
                at = parent.parent;
            }
            // A backing track called Kick does not turn Tracks into a kit.
            let kit = is_kit_folder(&track.name) || folders.iter().any(|name| is_kit_folder(name));
            // A person's choice of detection source wins over the name.
            let source = project
                .editing
                .group_of(track.id)
                .and_then(|group| group.tracks.iter().find(|mic| mic.track == track.id));
            let role = if source.map_or_else(|| kit && is_trigger_name(&track.name), |mic| mic.key) {
                FolderRole::Trigger
            } else if kit {
                FolderRole::Drum(kit_role(&track.name, &folders))
            } else {
                std::iter::once(track.name.as_str())
                    .chain(folders)
                    .find_map(|name| match name.trim().to_ascii_uppercase().as_str() {
                        "L" | "LEFT" => Some(FolderRole::Left),
                        "R" | "RIGHT" => Some(FolderRole::Right),
                        _ => None,
                    })?
            };
            Some((mixer_view_model::guid_of(track.id.into()), role))
        })
        .collect()
}

/// An envelope lane: its ground by the pack's `lane.envelope` with its
/// curve across it (drawn for where the view is), and a point page at each
/// point, as the view drew them.
fn envelope_row(look: &Look, lanes: &mut Lanes, view: &EnvelopeLaneView, colour: Option<u32>, (top, height): (f64, f64)) {
    let own = colour.map(rgb);
    let tint = own
        .map(|color| {
            look.track(Some(color))
                .mix(::theme::look::Color::hex("#ffffff").unwrap_or(look.items.score_ink), 0.35)
        })
        .unwrap_or_else(|| envelope_colour(&view.envelope, look));
    let values = Values::new()
        .text("lane.name", &view.envelope.name)
        .flag("lane.gain", view.gain)
        .color("lane.tint", tint)
        .color("track.color", look.track(own))
        .flag("track.has_color", own.is_some());
    let points = view.envelope.curve.clone();
    let drawn: Vec<(u32, u32)> = points.iter().map(|(at, value)| (at.to_bits(), value.to_bits())).collect();
    let items = view.automation_items.clone();
    let key = key_of((
        values.key(),
        drawn,
        items
            .iter()
            .map(|i| (&i.name, i.start.to_bits(), i.length.to_bits(), i.pooled))
            .collect::<Vec<_>>(),
    ));
    let follow: Follow = Arc::new(
        move |canvas: &mut dyn ::theme::pages::Canvas, slot: &::theme::pages::SlotAt<'_>, camera: &arrangement_canvas::Camera| {
            if slot.name == "curve" {
                // The curve from the song's start, which is as far left of the
                // slot as the view is scrolled; it still ends at the slot's right.
                let rect = kurbo::Rect {
                    x0: slot.rect.x0 - camera.scroll * camera.zoom,
                    ..slot.rect
                };
                let moved = ::theme::pages::SlotAt { rect, ..*slot };
                // What the view has of it, and a point past each edge.
                let (from, to) = (camera.scroll, camera.scroll + slot.rect.width() / camera.zoom.max(f64::EPSILON));
                let first = points.partition_point(|point| f64::from(point.0) < from).saturating_sub(1);
                let last = (points.partition_point(|point| f64::from(point.0) <= to) + 1).min(points.len());
                for item in &items {
                    use kurbo::{Rect, Shape as _};
                    let left = rect.x0 + f64::from(item.start) * camera.zoom;
                    let right = left + f64::from(item.length) * camera.zoom;
                    let (a, b) = (left.max(slot.rect.x0), right.min(slot.rect.x1));
                    if b <= a {
                        continue;
                    }
                    let ink = slot.ink;
                    let top = rect.y0;
                    let mut fill = |r: Rect, alpha| {
                        canvas.fill(
                            slot.at,
                            peniko::Fill::NonZero,
                            &peniko::Brush::Solid(ink.with_alpha(alpha)),
                            None,
                            &r.to_path(0.1),
                        )
                    };
                    fill(Rect::new(a, top, b, rect.y1), if item.muted { 0.035 } else { 0.12 });
                    fill(Rect::new(a, top, b, top + 12.), if item.muted { 0.08 } else { 0.28 });
                    if left >= a {
                        fill(Rect::new(a, top, (a + 1.).min(b), rect.y1), 0.7);
                    }
                    if right <= b {
                        fill(Rect::new((b - 1.).max(a), top, b, rect.y1), 0.7);
                    }
                    let label = format!("{}{}", if item.pooled { "∞ " } else { "" }, item.name);
                    if b - a > label.chars().count() as f64 * 6. + 8. {
                        ::theme::pages::text(canvas, slot.at, (a + 4., top + 1.), 10., ink, &label);
                    }
                }
                timeline_lanes::slots::curve(canvas, &moved, &points[first..last], camera.zoom as f32);
            }
        },
    );
    let row = lanes.rows.len();
    // By whether it is picked, then whether somebody's own hand wrote it.
    let looks = [(false, false), (false, true), (true, false), (true, true)].map(|(selected, authored)| {
        let values = Values::new()
            .color("lane.tint", tint)
            .flag("point.selected", selected)
            .flag("point.authored", authored);
        let key = key_of(values.key());
        (values, key)
    });
    let (point, point_key) = (&looks[0].0, looks[0].1);
    for (index, (time, value)) in view.envelope.points.iter().enumerate() {
        if view
            .automation_items
            .iter()
            .any(|i| !i.muted && *time >= i.start && *time < i.start + i.length)
        {
            continue;
        }
        let selected = view.selected.contains(&index);
        let (point, point_key) = &looks[usize::from(selected) * 2 + usize::from(view.authored.contains(&index))];
        let down = (2.0 + (1.0 - f64::from(value.clamp(0.0, 1.0))) * (height - 4.0)) / (height + 1.0);
        lanes.dots.push(Dot {
            row,
            at: f64::from(*time),
            down,
            size: if selected { (10.0, 10.0) } else { (7.0, 7.0) },
            page: "envelope.point",
            values: point.clone(),
            key: *point_key,
        });
    }
    for (_, at, value) in view.automation_items.iter().filter(|i| !i.muted).flat_map(|i| &i.handles) {
        let down = (2. + (1. - value) * (height - 4.)) / (height + 1.);
        lanes.dots.push(Dot {
            row,
            at: *at,
            down,
            size: (6., 6.),
            page: "envelope.point",
            values: point.clone(),
            key: point_key,
        });
    }
    // Its head in the panel, as the panel drew it (`tcp.envelope`).
    let head_values = Values::new()
        .text("lane.name", &view.envelope.name)
        .flag("envelope.armed", view.armed)
        .flag("envelope.bypassed", view.bypassed)
        .flag("envelope.fx_param", view.envelope.name.contains('/'))
        .num(
            "envelope.value",
            view.selected
                .last()
                .and_then(|i| view.envelope.points.get(*i))
                .map_or(0., |p| f64::from(p.1)),
        )
        .text("envelope.readout", &view.readout)
        .color("lane.tint", tint);
    let head = Some(arrangement_canvas::Head {
        strip: None,
        page: "tcp.envelope",
        key: key_of(head_values.key()),
        values: head_values,
        meter: None,
        at_height: None,
    });
    lanes.rows.push(Row {
        top,
        height: height + 1.0,
        page: "lane.envelope",
        values,
        key,
        fill: None,
        head,
        layers: Vec::new(),
        follow: Some(follow),
        scales: false,
    });
}

/// What the rows' heads in the track panel show besides their tracks.
pub(crate) struct Heads<'a> {
    /// Who the rows are for: the page they're drawn by.
    pub rows: crate::tcp::RowsFor,
    /// How deep in folders each track is, by its index.
    pub depths: &'a [u32],
    /// The folders shut.
    pub folded: &'a [track::TrackId],
    /// A track's name being typed, and what's typed so far.
    pub renaming: Option<(track::TrackId, &'a str)>,
    /// The panel's width, as the heads are drawn.
    pub width: f32,
}

/// The project's items' rows by id: they come first, in id order, the shut
/// folders' after them.
struct ById<'a>(&'a [Item]);

impl<'a> ById<'a> {
    fn of(rows: &'a [Item]) -> ById<'a> {
        let end = rows.iter().rposition(|row| &*row.kind != "folder").map_or(0, |last| last + 1);
        ById(&rows[..end])
    }

    fn get(&self, id: item::ItemId) -> Option<&'a Item> {
        self.0.binary_search_by_key(&id, |row| row.id).ok().map(|at| &self.0[at])
    }
}

/// A trigger is still a member of the span for edits and detection.
/// Neither the combined waveform nor its gain should follow its pulses.
fn folder_sources<'a>(
    span: &'a timeline_view_model::folds::Span,
    items: &'a ById<'a>,
    roles: &'a HashMap<String, FolderRole>,
) -> impl Iterator<Item = &'a Item> {
    span.items
        .iter()
        .filter_map(|id| items.get(*id))
        .filter(|row| roles.get(&*row.track_guid) != Some(&FolderRole::Trigger))
}

/// A shut folder's span as its drums, one waveform each over the rest
/// (old Studio's kit layers): everything else, then the toms, the snare and
/// the kick on top, each the loudest of its children's waveforms (`fold_waves`),
/// the drums in their colours (`kit`: the kick's, the snare's, the toms').
/// A folder that's no kit is one layer in the item's own ink.
fn folded_wave(
    span_row: &Item,
    span: &timeline_view_model::folds::Span,
    items: &ById<'_>,
    waves: Option<Stores<'_>>,
    peaks_for: &mut impl FnMut(Stores<'_>, &media::MediaId) -> Option<Arc<media::MediaPeaks>>,
    (gates, hits, stack): (&mut kit_gate::Gates, &[timeline_view_model::hits::HitMark], Option<&TrackLanes>),
    (roles, kit): (&HashMap<String, FolderRole>, [peniko::Color; 3]),
) -> Option<Arc<dyn arrangement_canvas::Wave>> {
    let waves = waves?;
    // Each child where it starts in the span, by its drum.
    type Members = Vec<(f64, Arc<dyn arrangement_canvas::Wave>)>;
    let in_kit = matches!(roles.get(&*span_row.track_guid), Some(FolderRole::Drum(_)));
    let mut sides: [Members; 2] = Default::default();
    let mut by_role: Vec<(LaneRole, Members)> = Vec::new();
    for item in folder_sources(span, items, roles) {
        let Some(peaks) = item.media.as_ref().and_then(|media| peaks_for(waves, media)) else {
            continue;
        };
        let wave = crate::levelled::levelled(
            Arc::new(timeline_lanes::waveform::PeaksWave {
                peaks,
                warp: item.plays(),
                looped: item.looped,
                length: item.length.as_seconds(),
            }),
            timeline_view_model::level::Level {
                gain: item.level.gain * waves.scale,
                ..item.level
            },
            Vec::new(),
        );
        let at = item.position.as_seconds() - span.start;
        let role = match roles.get(&*item.track_guid) {
            Some(FolderRole::Drum(role)) if in_kit => *role,
            Some(FolderRole::Left) if !in_kit => {
                sides[0].push((at, wave));
                continue;
            }
            Some(FolderRole::Right) if !in_kit => {
                sides[1].push((at, wave));
                continue;
            }
            _ => LaneRole::Other,
        };
        match by_role.iter_mut().find(|(own, _)| *own == role) {
            Some((_, members)) => members.push((at, wave)),
            None => by_role.push((role, vec![(at, wave)])),
        }
    }
    let length = span.end - span.start;
    if by_role.is_empty() && sides.iter().all(|side| !side.is_empty()) {
        let [left, right] = sides.map(|items| Arc::new(arrangement_canvas::Joined::new(items, length)));
        return Some(Arc::new(arrangement_canvas::Layered::sides(left, right, length)));
    }
    let mono: Members = sides.into_iter().flatten().collect();
    if !mono.is_empty() {
        if let Some((_, members)) = by_role.iter_mut().find(|(role, _)| *role == LaneRole::Other) {
            members.extend(mono);
        } else {
            by_role.push((LaneRole::Other, mono));
        }
    }
    if by_role.is_empty() {
        return None;
    }
    let ink = |role: LaneRole| match role {
        LaneRole::Kick => Some(kit[0]),
        LaneRole::Snare => Some(kit[1]),
        LaneRole::Toms => Some(kit[2]),
        LaneRole::Other => None,
    };
    let mut layers: Vec<(Arc<dyn arrangement_canvas::Wave>, Option<peniko::Color>)> = Vec::new();
    for role in [LaneRole::Other, LaneRole::Toms, LaneRole::Snare, LaneRole::Kick] {
        if let Some((_, members)) = by_role.iter_mut().find(|(own, _)| *own == role) {
            members.sort_by(|a, b| a.0.total_cmp(&b.0));
            layers.push((
                {
                    let joined = Arc::new(arrangement_canvas::Joined::new(std::mem::take(members), length));
                    gates.layer(joined, span, role, hits, stack)
                },
                ink(role).map(|ink| if span_row.muted { ink.multiply_alpha(0.58) } else { ink }),
            ));
        }
    }
    Some(Arc::new(arrangement_canvas::Layered::new(layers, length)))
}

#[test]
fn only_kit_folders_have_drum_layers() {
    use track::{Track, TrackAction, TrackId};
    let song = project::ProjectState::default()
        .apply_all(
            &[
                (1, "Tracks", None),
                (2, "Kick", Some(1)),
                (3, "Drums", None),
                (4, "Kick", Some(3)),
                (5, "In", Some(4)),
            ]
            .map(|(id, name, parent)| {
                TrackAction::AddTrack {
                    track: Track {
                        parent: parent.map(TrackId),
                        ..Track::new(TrackId(id), name)
                    },
                }
                .into()
            }),
        )
        .unwrap();
    let roles = roles(&song);
    let role = |id| roles.get(&mixer_view_model::guid_of(TrackId(id).into())).copied();
    assert_eq!(role(2), None);
    assert_eq!(role(5), Some(FolderRole::Drum(LaneRole::Kick)));
}

/// A lighting item's lanes as its picture's layers: each with its clips'
/// names, and its own picture (`apart`, a lane each) if there is one.
fn lighting_layers(
    lights: &lighting_item_preview::LightPreview,
    apart: &[Arc<dyn arrangement_canvas::Tiles>],
) -> Vec<arrangement_canvas::PictureLayer> {
    let layer = |(n, name): (usize, &String)| arrangement_canvas::PictureLayer {
        name: name.clone(),
        chips: lights
            .clips
            .iter()
            .filter(|clip| clip.lane == n && !clip.muted)
            .map(|clip| arrangement_canvas::Chip {
                start: f64::from(clip.start),
                length: f64::from(clip.length),
                name: clip.name.clone(),
            })
            .collect(),
        tiles: apart.get(n).cloned(),
    };
    lights.lanes.iter().enumerate().map(layer).collect()
}

#[cfg(test)]
mod send_probe {
    #[allow(dead_code)]
    fn sendable<T: Send + Sync>() {}
    #[test]
    fn probe() {
        sendable::<::theme::look::Look>();
        sendable::<project::ProjectState>();
        sendable::<mixer_view_model::Strip>();
        sendable::<timeline_view_model::ItemRow>();
        sendable::<timeline_view_model::ItemPreview>();
        sendable::<media::PeakStoreRef>();
        sendable::<media::MediaStoreRef>();
    }
}

/// A bracket for a marked range or a single flag for a point. Scrolling
/// through a long range keeps its rail, without inventing another start.
fn take_marks(
    canvas: &mut dyn ::theme::pages::Canvas,
    at: kurbo::Affine,
    rect: kurbo::Rect,
    camera: &arrangement_canvas::Camera,
    marks: &[timeline_view_model::take_marks::TakeMark],
    accent: peniko::Color,
) {
    use kurbo::{Rect, Shape as _};
    for (i, mark) in marks.iter().enumerate() {
        let (a, b) = (camera.x_of(mark.from), camera.x_of(mark.to));
        if a > rect.x1 || b < rect.x0 {
            continue;
        }
        let ink = mark.color.map_or(accent, |color| ::theme::pages::paint_of(rgb(color)));
        let y = rect.y1 - 2.;
        let mut fill = |box_: Rect| canvas.fill(at, peniko::Fill::NonZero, &peniko::Brush::Solid(ink), None, &box_.to_path(0.1));
        fill(Rect::new(a - 1., y - 7., a + 1., y + 1.));
        if b > a {
            fill(Rect::new(a.max(rect.x0), y - 1., b.min(rect.x1), y + 1.));
            fill(Rect::new(b - 1., y - 7., b + 1., y + 1.));
        } else {
            fill(Rect::new(a, y - 7., a + 5., y - 4.));
        }
        let next = marks.get(i + 1).map_or(rect.x1, |m| camera.x_of(m.from));
        let left = a.max(rect.x0) + 4.;
        if rect.height() >= 22. && !mark.name.is_empty() && next.min(rect.x1) - left > mark.name.chars().count() as f64 * 8. {
            ::theme::pages::text(canvas, at, (left, y - 14.), 10., ink, &mark.name);
        }
    }
}

// Anchor the drawing to the 90th percentile of one-second peaks.
// A single clipped mic or count-in must not flatten the other passes.
fn folder_scale(peaks: &mut [f32]) -> f64 {
    if peaks.is_empty() {
        return 1.;
    }
    let n = (peaks.len() - 1) * 9 / 10;
    let peak = f64::from(*peaks.select_nth_unstable_by(n, f32::total_cmp).1);
    if peak > 0. { (0.9 / peak).clamp(1., 32.) } else { 1. }
}

#[test]
fn folder_drawing_keeps_the_ratio_of_two_passes() {
    let scale = folder_scale(&mut [0.125, 0.25, 0.25, 1.]);
    assert_eq!(scale * 0.25, 0.9);
    assert_eq!(scale * 0.125, 0.45);
    assert_eq!(folder_scale(&mut []), 1.);
    assert_eq!(folder_scale(&mut [0.]), 1.);
    assert_eq!(folder_scale(&mut [1.]), 1.);
}

// Imported peak files can also carry spectral data with a large unsigned
// tag in the window field. Ask for one second, never the largest tag.
fn folder_level(peaks: &media::MediaPeaks) -> Option<&media::PeakLevel> {
    peaks.level_for(f64::from(peaks.rate))
}

#[test]
fn folder_scale_ignores_spectral_blocks_after_the_peak_ladder() {
    let level = |samples_per_peak| media::PeakLevel {
        samples_per_peak,
        channels: 1,
        pairs: Vec::new().into(),
    };
    let peaks = media::MediaPeaks {
        rate: 48000,
        levels: vec![level(160), level(48000), level(4294967181)],
    };
    assert_eq!(folder_level(&peaks).unwrap().samples_per_peak, 48000);
}

#[test]
fn folded_kit_draws_the_mics_without_the_trigger_pulses() {
    use track::{Track, TrackId};
    let tracks = [
        (1, "Drums", None),
        (2, "Kick", Some(1)),
        (3, "In", Some(2)),
        (4, "Trig", Some(2)),
        (5, "Triggers", Some(1)),
        (6, "T1 Trig", Some(5)),
    ];
    let song = project::ProjectState::from_parts(
        tracks.map(|(id, name, parent)| Track {
            parent: parent.map(TrackId),
            ..Track::new(TrackId(id), name)
        }),
        [3, 4, 6].map(|id| item::Item::new(item::ItemId(id), TrackId(id), "audio", 0., 1.)),
    );
    let mut rows = timeline_view_model::items(&song, None);
    for row in &mut rows {
        row.media = Some(media::MediaId(format!("{}.wav", row.id.0)));
    }
    let items = ById::of(&rows);
    let spans = timeline_view_model::folds::spans(&song, &[TrackId(1)]);
    assert_eq!(spans[0].items.len(), 3, "a folder edit still reaches all tracks");
    let folder = timeline_view_model::folds::rows(&song, &spans, &[]);
    let store: media::PeakStoreRef = Arc::new(media::FakePeakStore::new());
    let mut requested = Vec::new();
    folded_wave(
        &folder[0],
        &spans[0],
        &items,
        Some(Stores {
            scale: 1.,
            store: &store,
            media: None,
        }),
        &mut |_, media| {
            requested.push(media.0.clone());
            None
        },
        (&mut Default::default(), &[], None),
        (&roles(&song), [peniko::Color::BLACK; 3]),
    );
    assert_eq!(requested, ["3.wav"]);
}
