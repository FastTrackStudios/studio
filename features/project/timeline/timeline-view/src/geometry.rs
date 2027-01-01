//! What the arrangement publishes of what it draws (#1138): its lanes, its
//! items and each item page's hit areas, this person's selection, razor
//! areas and time selection, as `tool::Geometry` in the lanes' own
//! coordinates (time 0 at x 0, the first lane's top at y 0), with time
//! across as an axis. Tools, overlays and annotations read it; nothing
//! here is drawn.
//!
//! An item's hit areas are where the pack's page puts them (`@start`,
//! `@fade-in`, or a theme's own `@top`), each a child anchor of kind
//! `item@<area>`: a theme that moves its trim zone moves the anchor, and
//! the tools follow.

use std::collections::HashMap;
use std::hash::{Hash, Hasher as _};
use std::sync::Arc;

use ::theme::look::Look;
use timeline::Timeline;
use timeline_view_model::{ItemRow, drag::lanes::Depth};
use tool::{Along, Anchor, Axis, Geometry, Name, Rect, Value};
use track::TrackId;

/// A track whose lanes are shown: its lanes, top to bottom, and its comp's
/// areas (the lane each takes from, its start and end, seconds).
pub(crate) type TakeLanes = (TrackId, Vec<comping::LaneId>, Vec<(usize, f64, f64)>);

/// A track panel row: its track, top, height and its page's hit areas.
pub(crate) type PanelRow = (mixer::StripId, f32, f32, Arc<Vec<(String, kurbo::Rect)>>);

/// The lanes as this window lays them out, and what's in them.
pub(crate) struct Laid<'a> {
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: &'a [(Option<TrackId>, f32, f32)],
    /// Each track's id and colour (its items' colour when they have none).
    pub colours: &'a [(TrackId, Option<u32>)],
    pub items: &'a [ItemRow],
    pub spans: &'a [timeline_view_model::folds::Span],
    /// Each track whose take lanes show, its lanes top first (they share
    /// its row's height equally), and its comp's areas (lane index, start
    /// and end in seconds).
    pub take_lanes: &'a [TakeLanes],
    /// Each track with a lane for each kind of item, by its guid.
    pub kinds: &'a HashMap<String, Vec<String>>,
    /// Each track's take lanes by its guid: which an item is drawn on (in
    /// its lane's band when they show; when not, only if its lane plays).
    pub lanes: &'a HashMap<String, crate::canvas::TrackLanes>,
    pub pixels_per_second: f32,
    pub envelopes: &'a [EnvelopeLane],
    /// Every track's name.
    pub names: &'a [(TrackId, String)],
    /// What's known of an item's media: whether it's offline, and whether
    /// its waveform is drawn.
    pub media: &'a dyn Fn(&ItemRow) -> Media,
    /// The staff an item is engraved as, when it can be.
    pub scores: Scores<'a>,
    /// Set when a staff on screen isn't engraved yet.
    pub waits: &'a Waits,
    /// What the last publish made, each part kept until what it's made
    /// from changes ([`Kept`]).
    pub kept: &'a std::cell::RefCell<Kept>,
    /// The track panel, left of the lanes (x negative): its width, and each
    /// row's track, top, height and its page's hit areas.
    pub panel: (f32, &'a [PanelRow]),
    /// The panel under the last row (where a double-click adds a track): its
    /// top and height.
    pub empty: (f32, f32),
    /// The track whose name is being typed, if one is.
    pub renaming: Option<TrackId>,
    /// The ruler, above the lanes: its top (negative) and height.
    pub ruler: (f32, f32),
    /// Where each bar starts on the ruler, seconds (the first is bar 1).
    pub bars: &'a [f64],
    /// The regions and markers on their bands: each one's name, start and
    /// end (a marker's end its start), seconds.
    pub regions: &'a [(String, f64, f64)],
    pub markers: &'a [(String, f64, f64)],
    /// The bands under the ruler, above the lanes: each one's name
    /// (`regions`, `markers`, `tempo`, `key`, `chords`), top (negative) and
    /// height.
    pub bands: &'a [(&'static str, f32, f32)],
    /// The tempo band's chips: what each is (`tempo`, `signature`), its
    /// tempo point (none: the song's own), where it starts and how wide it
    /// is, pixels.
    pub chips: &'a [(&'static str, Option<usize>, f64, f64)],
    /// The content's size, and what's on screen of it.
    pub size: (f32, f32),
    pub visible: (f32, f32, f32, f32),
}

/// An envelope lane as laid out: its envelope and name, its track, its top
/// and height, and its points (seconds, value 0 to 1).
pub(crate) struct EnvelopeLane {
    pub over_media: bool,
    pub id: automation::EnvelopeId,
    pub name: String,
    pub track: mixer::StripId,
    pub top: f32,
    pub height: f32,
    pub points: Vec<(f32, f32)>,
}

/// What's known of an item's media.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Media {
    /// The media's id, when it's offline.
    pub offline: Option<String>,
    /// Whether its waveform is drawn (its peaks are here, it's online).
    pub waveform: bool,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// Whether a span `x..x + w` is within half a view's width of what's on screen.
fn near_across(visible: &Rect, x: f64, w: f64) -> bool {
    x + w >= visible.x - visible.w / 2.0 && x <= visible.x + 1.5 * visible.w
}

/// Whether a span `y..y + h` is within half a view's height of what's on screen.
fn near_down(visible: &Rect, y: f64, h: f64) -> bool {
    y + h >= visible.y - visible.h / 2.0 && y <= visible.y + 1.5 * visible.h
}

/// The narrowest an item is drawn with its page's hit areas published
/// (its trims, fades, its waveform's slot), pixels: narrower, it is one box
/// (a drum edit's slices at a song's zoom are a few pixels each, and laying
/// out each one's page was most of what publishing cost).
pub(crate) const TARGETS_MIN_PX: f64 = 16.0;

/// Each item's page's hit areas and its waveform's slot, with the key of
/// what they were laid out from.
type LaidOut = (u64, Arc<Areas>);

/// An item page's hit areas, and its waveform's slot.
type Areas = (Vec<(String, kurbo::Rect)>, Option<kurbo::Rect>);

/// The score items' staves ([`Laid::scores`]) by the item's guid.
pub(crate) type Scores<'a> = &'a dyn Fn(&ItemRow) -> Option<crate::score::ScoreDetail>;

/// What a publish left out, for want of an engraving: the notes of a staff
/// on screen. Published again once it's there.
pub(crate) type Waits = std::cell::Cell<bool>;

/// A part of the geometry, kept with what it was made from.
type Part<K> = Option<(K, Arc<Vec<Anchor>>)>;

/// What the last publish made, each part kept until what it's made from
/// changes: an edit to one item publishes that item's anchors again, and
/// the rest (166 track rows and their hit areas, every lane, the ruler)
/// is the same anchors, shared ([`tool::Name`]), not made again.
#[derive(Default)]
pub(crate) struct Kept {
    /// The lanes, the ruler, its bars, the bands and what's on them.
    head: Part<u64>,
    /// The track panel's rows and their hit areas.
    panel: Part<u64>,
    envelopes: Part<u64>,
    takes: Part<u64>,
    /// Each item's anchors (it and its hit areas), by its id.
    items: HashMap<u64, (u64, Arc<Vec<Anchor>>)>,
    /// Each item's page's hit areas, by its id: laid out again only when
    /// its page or its size changed (a move keeps them).
    targets: HashMap<u64, LaidOut>,
}

/// A number for what a part is made from (floats by their bits).
#[derive(Default)]
struct Key(std::collections::hash_map::DefaultHasher);

impl Key {
    fn add(mut self, what: impl Hash) -> Key {
        what.hash(&mut self.0);
        self
    }

    fn num(self, what: f64) -> Key {
        self.add(what.to_bits())
    }

    fn done(&self) -> u64 {
        self.0.finish()
    }
}

/// `part`, kept when made from `key`; made again (and kept) when not.
fn kept(part: &mut Part<u64>, key: u64, make: impl FnOnce() -> Vec<Anchor>) -> Arc<Vec<Anchor>> {
    match part {
        Some((was, anchors)) if *was == key => anchors.clone(),
        _ => {
            let anchors = Arc::new(make());
            *part = Some((key, anchors.clone()));
            anchors
        }
    }
}

/// The arrangement's geometry, revision `revision`.
pub(crate) fn publish(look: &Look, timeline: &Timeline, laid: &Laid<'_>, revision: u64) -> Geometry {
    let mut kept_now = laid.kept.borrow_mut();
    let kept_now = &mut *kept_now;
    let look_key = std::ptr::from_ref(look) as usize;
    let picked: rustc_hash::FxHashSet<item::ItemId> = timeline.presence.items.iter().copied().collect();
    let visible = {
        let (vx, vy, vw, vh) = laid.visible;
        rect(f64::from(vx), f64::from(vy), f64::from(vw), f64::from(vh))
    };
    let pps = f64::from(laid.pixels_per_second);
    let width = f64::from(laid.size.0);
    // Each track's row, colour and name by its id, worked out once.
    let rows: HashMap<TrackId, (f64, f64)> = laid
        .rows
        .iter()
        .rev()
        .filter_map(|(t, top, height)| Some(((*t)?, (f64::from(*top), f64::from(*height)))))
        .collect();
    let row = |track: TrackId| rows.get(&track).copied();
    let names: HashMap<TrackId, Name> = laid.names.iter().rev().map(|(t, name)| (*t, Name::from(name))).collect();
    let name_of = |track: TrackId| names.get(&track).cloned().unwrap_or_default();
    let colours: HashMap<TrackId, Option<u32>> = laid.colours.iter().rev().copied().collect();
    let lane_of: HashMap<TrackId, Name> = rows.keys().map(|t| (*t, Name::from(format!("lane:{}", t.0)))).collect();
    let lane_name = |track: TrackId| {
        lane_of
            .get(&track)
            .cloned()
            .unwrap_or_else(|| Name::from(format!("lane:{}", track.0)))
    };
    let mut anchors: Vec<Anchor> = Vec::new();

    // The lanes, the ruler and its bars, the bands and what's on them.
    let head_key = {
        let mut key = Key::default().num(width).num(pps).add(laid.names);
        for (t, top, height) in laid.rows {
            key = key.add(t).add(top.to_bits()).add(height.to_bits());
        }
        key = key.add(laid.ruler.0.to_bits()).add(laid.ruler.1.to_bits());
        for bar in laid.bars {
            key = key.num(*bar);
        }
        for (name, top, height) in laid.bands {
            key = key.add(name).add(top.to_bits()).add(height.to_bits());
        }
        for (label, start, end) in laid.regions.iter().chain([("".to_owned(), -1.0, -1.0)].iter()).chain(laid.markers) {
            key = key.add(label).num(*start).num(*end);
        }
        for (kind, index, x, w) in laid.chips {
            key = key.add(kind).add(index).num(*x).num(*w);
        }
        key.done()
    };
    anchors.extend(
        kept(&mut kept_now.head, head_key, || head(laid, pps, &lane_name, &name_of))
            .iter()
            .cloned(),
    );

    // The track panel's rows, and their page's hit areas (`@number`…).
    let panel_key = {
        let mut key = Key::default()
            .add(laid.panel.0.to_bits())
            .add(laid.empty.0.to_bits())
            .add(laid.empty.1.to_bits())
            .add(laid.renaming)
            .add(laid.names);
        for (track, top, height, targets) in laid.panel.1 {
            key = key
                .add(track)
                .add(top.to_bits())
                .add(height.to_bits())
                .add(Arc::as_ptr(targets) as usize);
        }
        key.done()
    };
    anchors.extend(kept(&mut kept_now.panel, panel_key, || panel(laid, &name_of)).iter().cloned());

    // Envelope lanes, their page's hit areas (its foot) and their points.
    let envelopes_key = {
        let mut key = Key::default().num(width).num(pps).add(look_key).add(laid.panel.0.to_bits());
        for envelope in laid.envelopes {
            key = key
                .add(envelope.id.0)
                .add(envelope.over_media)
                .add(&envelope.name)
                .add(envelope.track)
                .add(envelope.top.to_bits())
                .add(envelope.height.to_bits())
                .add(
                    match envelope.track {
                        mixer::StripId::Track(id) => name_of(id),
                        _ => Name::from("MASTER"),
                    }
                    .as_str(),
                );
            for (time, value) in &envelope.points {
                key = key.add(time.to_bits()).add(value.to_bits());
            }
        }
        key.done()
    };
    anchors.extend(
        kept(&mut kept_now.envelopes, envelopes_key, || envelopes(look, laid, pps, &name_of))
            .iter()
            .cloned(),
    );

    // Take lanes, stacked under their track's head, and their comps' areas.
    let takes_key = {
        let mut key = Key::default().num(width).num(pps);
        for (track, lanes, areas) in laid.take_lanes {
            key = key
                .add(track)
                .add(lanes)
                .add(row(*track).map(|(top, height)| (top.to_bits(), height.to_bits())));
            for (lane, start, end) in areas {
                key = key.add(lane).num(*start).num(*end);
            }
        }
        key.done()
    };
    anchors.extend(
        kept(&mut kept_now.takes, takes_key, || takes(laid, pps, &row, &lane_name))
            .iter()
            .cloned(),
    );

    // The items near what's on screen, each with its hit areas.
    let mut joints: Vec<Joint> = Vec::new();
    let (mut items_now, mut targets_now) = (HashMap::new(), HashMap::new());
    // Each lane's track by its guid, worked out once (an item names its
    // track by guid).
    let by_guid: HashMap<String, TrackId> = laid
        .rows
        .iter()
        .filter_map(|(t, _, _)| *t)
        .map(|t| (mixer_view_model::guid_of(t.into()), t))
        .collect();
    let mut folded = laid.spans.iter();
    // Only near what's on screen: within half a view's width and height
    // of it (what a scroll reaches before the next publish). What's far
    // off isn't drawn; across is checked first, as it's the cheapest.
    let across = |item: &ItemRow| (item.position.as_seconds() * pps, (item.length.as_seconds() * pps).max(2.0));
    let mut near: Vec<_> = laid
        .items
        .iter()
        .filter_map(|item| {
            let span = (&*item.kind == "folder").then(|| folded.next()).flatten();
            let (x, w) = across(item);
            if !near_across(&visible, x, w) {
                return None;
            }
            // Its track by the lanes drawn (every track with a lane, a mixer
            // strip or not: a lighting track too), its colour by the strip's.
            let id = by_guid.get(&*item.track_guid).copied()?;
            let depth = Depth {
                in_band: item.lane.is_some() && laid.take_lanes.iter().any(|(shown, _, _)| *shown == id),
                muted: item.muted,
                start: item.position.as_seconds(),
            };
            Some((depth, item, span, id))
        })
        .collect();
    // The last is on top ([`Geometry::at`]): in the order they're drawn.
    near.sort_by(|(a, ..), (b, ..)| a.against(*b));
    for (_, item, span, id) in near {
        let (x, w) = across(item);
        let colour = colours.get(&id).copied().flatten();
        let Some((top, height)) = row(id) else { continue };
        let (mut y, mut h) = (top + 1.0, height - 3.0);
        // On no lane, over open ones: in the head, as it's drawn.
        if item.lane.is_none()
            && let Some((_, order, _)) = laid.take_lanes.iter().find(|(shown, _, _)| *shown == id)
        {
            let (head, each) = timeline_view_model::drag::lane_stack(height, order.len());
            if each >= arrangement_canvas::LANE_MIN_PX {
                h = head - 3.0;
            }
        }
        if let (Some(lane), Some(own)) = (item.lane, laid.lanes.get(&*item.track_guid)) {
            let shown = laid.take_lanes.iter().find(|(shown, _, _)| *shown == id);
            if span.is_some() && !own.comp.is_empty() {
                let head = shown.and_then(|(_, order, _)| {
                    let (head, each) = timeline_view_model::drag::lane_stack(height, order.len());
                    (each >= arrangement_canvas::LANE_MIN_PX).then_some(head)
                });
                for (index, area) in own.comp.iter().enumerate().filter(|(_, area)| area.lane == lane) {
                    let left = x.max(area.start * pps);
                    let right = (x + w).min(area.end * pps);
                    if right > left {
                        anchors.push(
                            Anchor::new(
                                format!("item:{}:passage:{index}", item.guid),
                                "item",
                                rect(left, y, right - left, head.unwrap_or(height) - 3.0),
                            )
                            .inside(lane_name(id))
                            .with("kind", Value::Text("folder".into()))
                            .with("start", Value::Num(area.start.max(item.position.as_seconds())))
                            .with(
                                "end",
                                Value::Num(area.end.min(item.position.as_seconds() + item.length.as_seconds())),
                            )
                            .with("length", Value::Num((right - left) / pps)),
                        );
                    }
                }
                if head.is_none() {
                    continue;
                }
            }
            match shown {
                // Lanes too thin to read: what plays, the row's height (the canvas's rule).
                Some((_, order, _)) if timeline_view_model::drag::lane_stack(height, order.len()).1 < arrangement_canvas::LANE_MIN_PX => {
                    if !own.plays.contains(&lane) {
                        continue;
                    }
                }
                Some((_, order, _)) => {
                    // (As it's drawn: one put away that plays, in the head.)
                    match order.iter().position(|each| *each == lane) {
                        Some(n) => {
                            let (lane_top, each) = timeline_view_model::drag::lane_band(height, order.len(), n);
                            (y, h) = (top + lane_top + 1.0, (each - 2.0).max(1.0));
                        }
                        None if !own.plays.contains(&lane) => continue,
                        None => h = timeline_view_model::drag::lane_stack(height, order.len()).0 - 3.0,
                    }
                }
                None if !own.plays.contains(&lane) => continue,
                None => {}
            }
        }
        if let Some(kinds) = laid.kinds.get(&*item.track_guid)
            && let Some(n) = kinds.iter().position(|kind| **kind == *item.kind)
        {
            // (Too thin to read: the row's height, the canvas's rule.)
            let (lane_top, each) = timeline_view_model::kind_lanes::band(height, kinds.len(), n);
            if each >= arrangement_canvas::LANE_MIN_PX {
                (y, h) = (top + lane_top + 1.0, (each - 2.0).max(1.0));
            }
        }
        if !near_down(&visible, y, h) {
            continue;
        }
        let media = (laid.media)(item);
        let selected = item.selected
            || picked.contains(&item.id)
            || span.is_some_and(|span| !picked.is_empty() && span.items.iter().all(|id| picked.contains(id)));
        let offline = media.offline.is_some() && !media.waveform;
        // What its hit areas are laid out from: its page, its size.
        let targets_key = Key::default()
            .add((
                &item.kind,
                &item.label,
                item.media.is_some(),
                item.muted,
                item.selected,
                colour,
                offline,
                media.waveform,
            ))
            .add((
                w.to_bits(),
                h.to_bits(),
                item.fade_in.to_bits(),
                item.fade_out.to_bits(),
                laid.pixels_per_second.to_bits(),
                look_key,
            ))
            .done();
        // And its anchors: those, where it is, what it says.
        let key = Key::default()
            .add(targets_key)
            .num(x)
            .num(y)
            .add(selected)
            .add(&media.offline)
            .add(id)
            .add(name_of(id).as_str())
            .num(item.position.as_seconds())
            .num(item.length.as_seconds())
            .add(&item.guid)
            .done();
        let made = match kept_now.items.remove(&item.id.0) {
            Some((was, made)) if was == key => {
                if let Some(laid_out) = kept_now.targets.remove(&item.id.0) {
                    targets_now.insert(item.id.0, laid_out);
                }
                made
            }
            _ => {
                let laid_out = match kept_now.targets.remove(&item.id.0) {
                    Some((was, laid_out)) if was == targets_key || w < TARGETS_MIN_PX => laid_out,
                    _ if w < TARGETS_MIN_PX => Arc::new((Vec::new(), None)),
                    _ => {
                        let values = crate::arrangement_view::item_values(look, item, colour, offline, laid.pixels_per_second);
                        let page = crate::arrangement_view::item_page(&item.kind, item.media.is_some());
                        let places = look.pages.places(page, (w, h), &values);
                        for (area, _) in &places.targets {
                            report_area(page, area);
                        }
                        let peaks = media
                            .waveform
                            .then(|| places.slots.iter().find(|(name, _, _)| name == "peaks").map(|(_, at, _)| *at))
                            .flatten();
                        Arc::new((places.targets, peaks))
                    }
                };
                let made = Arc::new(item_anchors(
                    item,
                    (x, y, w, h),
                    selected,
                    &media,
                    lane_name(id),
                    name_of(id),
                    (w >= TARGETS_MIN_PX).then_some(&*laid_out),
                ));
                targets_now.insert(item.id.0, (targets_key, laid_out));
                made
            }
        };
        anchors.extend(made.iter().cloned());
        if w >= TARGETS_MIN_PX {
            let inset = |kind: &str| {
                made.iter()
                    .find(|a| a.kind == kind)
                    .map_or(timeline_view_model::drag::EDGE_PX, |target| {
                        timeline_view_model::tools::edge_margin(&made[0], target)
                    })
            };
            let edges = (inset("item@start"), inset("item@end"));
            anchors.extend(level_anchors(item, (x, y, w, h), selected, pps, edges));
            joints.push(Joint {
                margin: edges.0,
                track: id,
                lane: item.lane,
                start: item.position.as_seconds(),
                end: item.position.as_seconds() + item.length.as_seconds(),
                top: y,
                height: h,
                guid: item.guid.clone(),
            });
        }
        items_now.insert(item.id.0, (key, made));
        if w >= TARGETS_MIN_PX
            && let Some(score) = (laid.scores)(item)
        {
            let values = crate::arrangement_view::item_values(look, item, colour, offline, laid.pixels_per_second);
            let near = (visible.x - visible.w / 2.0, visible.x + 1.5 * visible.w);
            let on_screen = x + w > visible.x && x < visible.x + visible.w && y + h > visible.y && y < visible.y + visible.h;
            let (staff, ready) = staff_anchors(look, &score, (&*item.guid, &values), (x, y, w, h), pps, near);
            if on_screen && !ready {
                laid.waits.set(true);
            }
            anchors.extend(staff);
        }
    }
    kept_now.items = items_now;
    kept_now.targets = targets_now;
    anchors.extend(joins(joints, pps));
    // This person's selection, razor areas and time selection.
    let selected: Vec<&Anchor> = anchors
        .iter()
        .filter(|anchor| anchor.kind == "item" && anchor.flag("selected"))
        .collect();
    if let Some(bounds) = selected.iter().map(|anchor| anchor.rect).reduce(|a, b| a.union(&b)) {
        anchors.push(Anchor::new("selection", "selection", bounds).with("items", Value::Num(selected.len() as f64)));
    }
    for (n, area) in timeline.presence.razor.iter().enumerate() {
        if let Some((top, height)) = row(area.track) {
            anchors.push(
                Anchor::new(
                    format!("razor:{n}"),
                    "razor",
                    rect(area.range.start * pps, top, area.range.length() * pps, height),
                )
                .inside(lane_name(area.track)),
            );
        }
    }
    if let Some(range) = timeline.presence.time_selection {
        anchors.push(Anchor::new(
            "time-selection",
            "time-selection",
            rect(range.start * pps, 0.0, range.length() * pps, f64::from(laid.size.1)),
        ));
    }
    Geometry {
        view: "arrangement".into(),
        revision,
        size: (width, f64::from(laid.size.1)),
        visible,
        anchors,
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0.0, 0.0), (pps, 1.0)],
        }],
    }
}

/// An item on screen, as it may meet the one beside it.
struct Joint {
    margin: f64,
    track: TrackId,
    lane: Option<comping::LaneId>,
    start: f64,
    end: f64,
    top: f64,
    height: f64,
    guid: Arc<str>,
}

/// Where items next to each other on a track and lane meet, each a hit area
/// of the later one: a crossfade as wide as it is, an edit point as wide as
/// an item's edge.
fn joins(mut items: Vec<Joint>, pps: f64) -> Vec<Anchor> {
    use timeline_view_model::drag::joins::TOUCHING;
    items.sort_by(|a, b| (a.track, a.lane).cmp(&(b.track, b.lane)).then(a.start.total_cmp(&b.start)));
    let met = |pair: &[Joint]| {
        let [before, after] = pair else { return None };
        if (before.track, before.lane) != (after.track, after.lane) || after.start > before.end + TOUCHING || before.end >= after.end {
            return None;
        }
        let overlap = before.end - after.start;
        let (area, x, w) = if overlap > TOUCHING {
            ("crossfade", after.start * pps, overlap * pps)
        } else {
            ("boundary", after.start * pps - after.margin, 2.0 * after.margin)
        };
        Some(
            Anchor::new(
                format!("item:{}@{area}", after.guid),
                format!("item@{area}"),
                rect(x, after.top, w, after.height),
            )
            .inside(format!("item:{}", after.guid)),
        )
    };
    items.windows(2).filter_map(met).collect()
}

/// An item's fades, each as wide as it is, and across a selected audio
/// item its gain line.
fn level_anchors(item: &ItemRow, (x, y, w, h): (f64, f64, f64, f64), selected: bool, pps: f64, (left, right): (f64, f64)) -> Vec<Anchor> {
    use timeline_view_model::drag::gain;
    let id = Name::from(format!("item:{}", item.guid));
    let area = |name: &str, at: Rect| Anchor::new(format!("{id}@{name}"), format!("item@{name}"), at).inside(&id);
    let (into, out) = (item.fade_in * pps, item.fade_out * pps);
    let line = selected && (item.media.is_some() || &*item.kind == "folder") && w >= gain::LEAST_PX.0 && h >= gain::LEAST_PX.1;
    let db = gain::to_db(item.level.gain);
    [
        (into >= 2.0).then(|| area("fade-in-area", rect(x, y, into, h))),
        (out >= 2.0).then(|| area("fade-out-area", rect(x + w - out, y, out, h))),
        line.then(|| {
            area(
                "gain",
                rect(
                    x + left,
                    y + h * gain::line(db) - GAIN_PX,
                    (w - left - right).max(0.),
                    2.0 * GAIN_PX,
                ),
            )
            .with("db", Value::Num(db))
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// How close to its line, up or down, a press takes hold of an item's gain, pixels.
const GAIN_PX: f64 = 3.0;

/// The lanes, the ruler and its bars, the bands and what's on them.
fn head(laid: &Laid<'_>, pps: f64, lane_name: &dyn Fn(TrackId) -> Name, name_of: &dyn Fn(TrackId) -> Name) -> Vec<Anchor> {
    let width = f64::from(laid.size.0);
    let mut anchors = Vec::new();
    for (track, top, height) in laid.rows {
        if let Some(track) = track {
            anchors.push(
                Anchor::new(lane_name(*track), "lane", rect(0.0, f64::from(*top), width, f64::from(*height)))
                    .with("track", Value::Num(track.0 as f64))
                    .with("name", Value::Text(name_of(*track))),
            );
        }
    }
    let (ruler_top, ruler_h) = laid.ruler;
    anchors.push(Anchor::new(
        "ruler",
        "ruler",
        rect(0.0, f64::from(ruler_top), width, f64::from(ruler_h)),
    ));
    let ruler = Name::from("ruler");
    // Each bar's mark on the ruler, from its start to the next's.
    for (n, start) in laid.bars.iter().enumerate() {
        let end = laid.bars.get(n + 1).copied().unwrap_or(width / pps.max(f64::EPSILON));
        anchors.push(
            Anchor::new(
                format!("bar:{}", n + 1),
                "bar",
                rect(
                    start * pps,
                    f64::from(ruler_top),
                    ((end - start) * pps).max(1.0),
                    f64::from(ruler_h),
                ),
            )
            .inside(&ruler)
            .with("bar", Value::Num((n + 1) as f64)),
        );
    }
    for (name, top, height) in laid.bands {
        let band = Name::from(format!("band:{name}"));
        anchors.push(
            Anchor::new(&band, "band", rect(0.0, f64::from(*top), width, f64::from(*height))).with("band", Value::Text((*name).into())),
        );
        // Each region and marker on its band, by name.
        let marks = match *name {
            "regions" => laid.regions,
            "markers" => laid.markers,
            _ => &[],
        };
        let kind = if *name == "regions" { "region" } else { "marker" };
        for (n, (label, start, end)) in marks.iter().enumerate() {
            anchors.push(
                Anchor::new(
                    format!("{kind}:{}", n + 1),
                    kind,
                    rect(start * pps, f64::from(*top), ((end - start) * pps).max(1.0), f64::from(*height)),
                )
                .inside(&band)
                .with("name", Value::Text(label.into()))
                .with("number", Value::Num((n + 1) as f64)),
            );
        }
        if *name == "tempo" {
            for (kind, index, x, width) in laid.chips {
                let n = index.map_or(0, |index| index + 1);
                anchors.push(
                    Anchor::new(
                        format!("band:tempo@{kind}:{n}"),
                        format!("band@{kind}"),
                        rect(*x, f64::from(*top) + 2.0, *width, f64::from(*height) - 4.0),
                    )
                    .inside(&band)
                    .with("index", Value::Num(index.map_or(-1.0, |index| index as f64)))
                    .with("number", Value::Num(n as f64)),
                );
            }
        }
    }
    anchors
}

/// The track panel's rows, and their page's hit areas (`@number`…).
fn panel(laid: &Laid<'_>, name_of: &dyn Fn(TrackId) -> Name) -> Vec<Anchor> {
    let (panel_w, rows) = (f64::from(laid.panel.0), laid.panel.1);
    let (empty_top, empty_h) = laid.empty;
    let tcp = Name::from("tcp");
    let mut anchors = vec![Anchor::new(
        &tcp,
        "tcp",
        rect(-panel_w, 0.0, panel_w, f64::from(empty_top + empty_h)),
    )];
    for (track, top, height, targets) in rows {
        let row = match track {
            mixer::StripId::Track(id) => Name::from(format!("tcp:{}", id.0)),
            _ => Name::from("tcp:master"),
        };
        let top = f64::from(*top);
        let anchor = Anchor::new(&row, "tcp-row", rect(-panel_w, top, panel_w, f64::from(*height))).inside(&tcp);
        anchors.push(match track {
            mixer::StripId::Track(id) => anchor
                .with("track", Value::Num(id.0 as f64))
                .with("name", Value::Text(name_of(*id)))
                .with("renaming", Value::Flag(laid.renaming == Some(*id))),
            _ => anchor.with("master", Value::Flag(true)).with("name", Value::Text("MASTER".into())),
        });
        for (area, at) in targets.iter() {
            report_area("tcp.row", area);
            anchors.push(
                Anchor::new(
                    format!("{row}@{area}"),
                    format!("tcp-row@{area}"),
                    rect(-panel_w + at.x0, top + at.y0, at.width(), at.height()),
                )
                .inside(&row),
            );
        }
    }
    anchors.push(
        Anchor::new(
            "tcp-empty",
            "tcp-empty",
            rect(-panel_w, f64::from(empty_top), panel_w, f64::from(empty_h)),
        )
        .inside(&tcp),
    );
    anchors
}

/// Envelope lanes, and their page's hit areas (its foot), where the pack's
/// `lane.envelope` puts them (drawn a pixel taller, as the view draws it),
/// and their points.
fn envelopes(look: &Look, laid: &Laid<'_>, pps: f64, name_of: &dyn Fn(TrackId) -> Name) -> Vec<Anchor> {
    let mut anchors = Vec::new();
    for envelope in laid.envelopes {
        let lane = Name::from(format!("envelope:{}", envelope.id.0));
        let (top, height) = (f64::from(envelope.top), f64::from(envelope.height));
        let point_kind = if envelope.over_media {
            anchors.push(
                Anchor::new(&lane, "media-envelope", rect(0., top, f64::from(laid.size.0), height))
                    .with("envelope", Value::Num(envelope.id.0 as f64)),
            );
            "media-envelope@point"
        } else {
            let anchor = Anchor::new(&lane, "envelope-lane", rect(0.0, top, f64::from(laid.size.0), height))
                .with("envelope", Value::Num(envelope.id.0 as f64))
                .with("name", Value::Text((&envelope.name).into()));
            anchors.push(match envelope.track {
                mixer::StripId::Track(id) => anchor
                    .with("track", Value::Num(id.0 as f64))
                    .with("track_name", Value::Text(name_of(id))),
                mixer::StripId::Master(_) => anchor.with("track_name", Value::Text("MASTER".into())),
            });
            let values = ::theme::pages::Values::new().text("lane.name", &envelope.name);
            let width = f64::from(laid.panel.0);
            let head = Name::from(format!("{lane}:head"));
            anchors.push(
                Anchor::new(&head, "envelope-head", rect(-width, top, width, height)).with("envelope", Value::Num(envelope.id.0 as f64)),
            );
            for (area, at) in look.pages.places("tcp.envelope", (width, height + 1.), &values).targets {
                report_area("tcp.envelope", &area);
                anchors.push(
                    Anchor::new(
                        format!("{head}@{area}"),
                        format!("envelope-head@{area}"),
                        rect(-width + at.x0, top + at.y0, at.width(), at.height()),
                    )
                    .inside(&head),
                );
            }
            for (area, at) in look
                .pages
                .places("lane.envelope", (f64::from(laid.size.0), height + 1.0), &values)
                .targets
            {
                report_area("lane.envelope", &area);
                anchors.push(
                    Anchor::new(
                        format!("{lane}@{area}"),
                        format!("envelope-lane@{area}"),
                        // Keep the full scale clickable, including the zero line.
                        if area == "foot" {
                            rect(-width, top + height - at.height(), width, at.height())
                        } else {
                            rect(at.x0, top + at.y0, at.width(), at.height())
                        },
                    )
                    .inside(&lane),
                );
            }
            "envelope-lane@point"
        };
        // Its points, 7 px boxes where they're drawn (the canvas's dots).
        for (n, (time, value)) in envelope.points.iter().enumerate() {
            let (x, y) = (
                f64::from(*time) * pps,
                top + 2.0 + (1.0 - f64::from(value.clamp(0.0, 1.0))) * (height - 4.0),
            );
            anchors.push(
                Anchor::new(format!("{lane}@point:{}", n + 1), point_kind, rect(x - 3.5, y - 3.5, 7.0, 7.0))
                    .inside(&lane)
                    .with("index", Value::Num((n + 1) as f64)),
            );
        }
    }
    anchors
}

/// Take lanes, stacked under their track's head (the view model's lane
/// stack), and their comps' areas on the lanes they take from.
fn takes(laid: &Laid<'_>, pps: f64, row: &dyn Fn(TrackId) -> Option<(f64, f64)>, lane_name: &dyn Fn(TrackId) -> Name) -> Vec<Anchor> {
    let mut anchors = Vec::new();
    for (track, lanes, areas) in laid.take_lanes {
        if let Some((top, height)) = row(*track) {
            let parent = lane_name(*track);
            let band = |n: usize| timeline_view_model::drag::lane_band(height, lanes.len(), n);
            for (n, lane) in lanes.iter().enumerate() {
                let (lane_top, each) = band(n);
                anchors.push(
                    Anchor::new(
                        format!("take:{}:{}", track.0, lane.0),
                        "take-lane",
                        rect(0.0, top + lane_top, f64::from(laid.size.0), each),
                    )
                    .inside(&parent)
                    .with("lane", Value::Num(lane.0 as f64))
                    .with("number", Value::Num((n + 1) as f64)),
                );
            }
            for (lane, start, end) in areas {
                anchors.push(
                    Anchor::new(
                        format!("comp:{}:{lane}:{start}-{end}", track.0),
                        "comp-area",
                        rect(start * pps, top + band(*lane).0, ((end - start) * pps).max(1.0), band(*lane).1),
                    )
                    .inside(&parent)
                    .with("lane", Value::Num(*lane as f64))
                    .with("number", Value::Num((*lane + 1) as f64)),
                );
            }
        }
    }
    anchors
}

/// The staff of a score item at `(x, y, w, h)`, its bars and its notes,
/// between `near` across: `item:G/staff`, `item:G/bar:12` inside it and the
/// notes inside those. Whether every note there is told.
fn staff_anchors(
    look: &Look,
    score: &crate::score::ScoreDetail,
    (guid, values): (&str, &::theme::pages::Values),
    (x, y, w, h): (f64, f64, f64, f64),
    pps: f64,
    near: (f64, f64),
) -> (Vec<Anchor>, bool) {
    let places = look.pages.places("item.score", (w, h), values);
    let Some(slot) = places.slots.iter().find(|(name, _, _)| name == "staff").map(|(_, at, _)| *at) else {
        return (Vec::new(), true);
    };
    let (left, top) = (x + slot.x0, y + slot.y0);
    let (parts, ready) = score.parts(pps, slot.height(), (near.0 - left, near.1 - left));
    let item = format!("item:{guid}");
    let anchors = parts.into_iter().map(|part| {
        let at = rect(left + part.rect.x0, top + part.rect.y0, part.rect.width(), part.rect.height());
        let inside = part.inside.map_or_else(|| item.clone(), |inside| format!("{item}/{inside}"));
        let anchor = Anchor::new(format!("{item}/{}", part.id), format!("score-{}", part.kind), at).inside(inside);
        part.fields
            .into_iter()
            .fold(anchor, |anchor, (name, value)| anchor.with(name, Value::Num(value)))
    });
    (anchors.collect(), ready)
}

/// An item's anchors: it, at `(x, y, w, h)`, and its page's hit areas and
/// waveform slot when it's wide enough for them.
fn item_anchors(
    item: &ItemRow,
    (x, y, w, h): (f64, f64, f64, f64),
    selected: bool,
    media: &Media,
    lane: Name,
    track_name: Name,
    laid_out: Option<&Areas>,
) -> Vec<Anchor> {
    let id = Name::from(format!("item:{}", item.guid));
    let mut anchor = Anchor::new(&id, "item", rect(x, y, w, h))
        .inside(lane)
        .with("selected", Value::Flag(selected))
        .with("name", Value::Text(item.label.as_deref().unwrap_or_default().into()))
        .with("kind", Value::Text((&*item.kind).into()))
        .with("start", Value::Num(item.position.as_seconds()))
        .with("length", Value::Num(item.length.as_seconds()))
        .with("track_name", Value::Text(track_name));
    if let Some(offline) = &media.offline {
        anchor = anchor.with("offline", Value::Text(offline.into()));
    }
    let points = timeline_lanes::waveform::points_for(w as f32) as f64;
    if media.waveform {
        // As many points as its width draws.
        anchor = anchor.with("waveform", Value::Num(points));
    }
    let mut anchors = vec![anchor];
    if let Some((targets, peaks)) = laid_out {
        for (area, at) in targets {
            anchors.push(
                Anchor::new(
                    format!("{id}@{area}"),
                    format!("item@{area}"),
                    rect(x + at.x0, y + at.y0, at.width(), at.height()),
                )
                .inside(&id),
            );
        }
        if let Some(at) = peaks {
            anchors.push(
                Anchor::new(
                    format!("{id}%peaks"),
                    "item%peaks",
                    rect(x + at.x0, y + at.y0, at.width(), at.height()),
                )
                .inside(&id)
                .with("points", Value::Num(points)),
            );
        }
    }
    anchors
}

/// Keep extension targets published. Only the first use of each unknown
/// page/area pair needs a diagnostic, even for thousands of repeated clips.
fn unknown_area(page: &str, area: &str) -> Option<String> {
    let known = match page {
        "tcp.row" => timeline_view_model::tools::PANEL_CONTROLS.contains(&area) || matches!(area, "number" | "name" | "lanes" | "add"),
        "tcp.envelope" => matches!(area, "arm" | "bypass" | "hide" | "name"),
        "lane.envelope" => area == "foot",
        _ => matches!(area, "start" | "end" | "fade-in" | "fade-out"),
    };
    (!known).then(|| format!("{page}@{area}"))
}
fn report_area(page: &str, area: &str) {
    if let Some(target) = unknown_area(page, area) {
        // layout:allow(static) each unknown area is logged once per run; nothing is decided by it
        static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
        if SEEN
            .get_or_init(Default::default)
            .lock()
            .is_ok_and(|mut seen| seen.insert(target.clone()))
        {
            tracing::warn!(%target,"No built-in arrangement binding for this theme hit area");
        }
    }
}
#[test]
fn theme_edge_margin_reports_unknown_areas_with_the_page() {
    assert_eq!(unknown_area("item.audio", "strat").as_deref(), Some("item.audio@strat"));
    assert_eq!(unknown_area("item.audio", "start"), None);
    assert_eq!(unknown_area("tcp.row", "volume"), None);
    assert_eq!(unknown_area("lane.envelope", "foot"), None);
}
