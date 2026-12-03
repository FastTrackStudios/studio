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

use ::theme::look::Look;
use timeline::Timeline;
use timeline_view_model::ItemRow;
use tool::{Along, Anchor, Axis, Geometry, Rect, Value};
use track::TrackId;

/// A track whose lanes are shown: its lanes, top to bottom, and its comp's
/// areas (the lane each takes from, its start and end, seconds).
pub(crate) type TakeLanes = (TrackId, Vec<comping::LaneId>, Vec<(usize, f64, f64)>);

/// A track panel row: its track, top, height and its page's hit areas.
pub(crate) type PanelRow = (TrackId, f32, f32, Vec<(String, kurbo::Rect)>);

/// The lanes as this window lays them out, and what's in them.
pub(crate) struct Laid<'a> {
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: &'a [(Option<TrackId>, f32, f32)],
    /// Each track's id and colour (its items' colour when they have none).
    pub colours: &'a [(TrackId, Option<u32>)],
    pub items: &'a [ItemRow],
    /// Each track whose take lanes show, its lanes top first (they share
    /// its row's height equally), and its comp's areas (lane index, start
    /// and end in seconds).
    pub take_lanes: &'a [TakeLanes],
    /// Each track's take lanes by its guid: which an item is drawn on (in
    /// its lane's band when they show; when not, only if its lane plays).
    pub lanes: &'a std::collections::HashMap<String, crate::canvas::TrackLanes>,
    pub pixels_per_second: f32,
    pub envelopes: &'a [EnvelopeLane],
    /// Every track's name.
    pub names: &'a [(TrackId, String)],
    /// What's known of an item's media: whether it's offline, and whether
    /// its waveform is drawn.
    pub media: &'a dyn Fn(&ItemRow) -> Media,
    /// Each item's hit areas and waveform slot as last laid out, by what
    /// they were laid out from ([`Targets`]): an item laid out again only
    /// when it changed, not on every publish.
    pub targets: &'a std::cell::RefCell<Targets>,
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
    pub id: automation::EnvelopeId,
    pub name: String,
    pub track: TrackId,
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

/// The arrangement's geometry, revision `revision`.
/// Each item's page's hit areas and its waveform's slot, by the item's
/// anchor id, with the key of what they were laid out from.
pub(crate) type Targets = std::collections::HashMap<String, (u64, std::sync::Arc<(Vec<(String, kurbo::Rect)>, Option<kurbo::Rect>)>)>;

pub(crate) fn publish(look: &Look, timeline: &Timeline, laid: &Laid<'_>, revision: u64) -> Geometry {
    let (mut kept_targets, mut targets_now) = (std::mem::take(&mut *laid.targets.borrow_mut()), Targets::new());
    let look_key = std::ptr::from_ref(look) as usize;
    let visible = {
        let (vx, vy, vw, vh) = laid.visible;
        rect(f64::from(vx), f64::from(vy), f64::from(vw), f64::from(vh))
    };
    let pps = f64::from(laid.pixels_per_second);
    // Each track's row, colour and name by its id, worked out once.
    let rows: std::collections::HashMap<TrackId, (f64, f64)> = laid.rows.iter().rev().filter_map(|(t, top, height)| Some(((*t)?, (f64::from(*top), f64::from(*height))))).collect();
    let row = |track: TrackId| rows.get(&track).copied();
    let names: std::collections::HashMap<TrackId, &str> = laid.names.iter().rev().map(|(t, name)| (*t, name.as_str())).collect();
    let name_of = |track: TrackId| names.get(&track).map(|name| (*name).to_owned()).unwrap_or_default();
    let colours: std::collections::HashMap<TrackId, Option<u32>> = laid.colours.iter().rev().copied().collect();
    let mut anchors = Vec::new();
    for (track, top, height) in laid.rows {
        if let Some(track) = track {
            anchors.push(
                Anchor::new(format!("lane:{}", track.0), "lane", rect(0.0, f64::from(*top), f64::from(laid.size.0), f64::from(*height)))
                    .with("track", Value::Num(track.0 as f64))
                    .with("name", Value::Text(name_of(*track))),
            );
        }
    }
    let (ruler_top, ruler_h) = laid.ruler;
    anchors.push(Anchor::new("ruler", "ruler", rect(0.0, f64::from(ruler_top), f64::from(laid.size.0), f64::from(ruler_h))));
    // Each bar's mark on the ruler, from its start to the next's.
    for (n, start) in laid.bars.iter().enumerate() {
        let end = laid.bars.get(n + 1).copied().unwrap_or(f64::from(laid.size.0) / pps.max(f64::EPSILON));
        anchors.push(
            Anchor::new(format!("bar:{}", n + 1), "bar", rect(start * pps, f64::from(ruler_top), ((end - start) * pps).max(1.0), f64::from(ruler_h)))
                .inside("ruler")
                .with("bar", Value::Num((n + 1) as f64)),
        );
    }
    for (name, top, height) in laid.bands {
        anchors.push(Anchor::new(format!("band:{name}"), "band", rect(0.0, f64::from(*top), f64::from(laid.size.0), f64::from(*height))).with("band", Value::Text((*name).to_owned())));
        // Each region and marker on its band, by name.
        let marks = match *name {
            "regions" => laid.regions,
            "markers" => laid.markers,
            _ => &[],
        };
        let kind = if *name == "regions" { "region" } else { "marker" };
        for (n, (label, start, end)) in marks.iter().enumerate() {
            anchors.push(
                Anchor::new(format!("{kind}:{}", n + 1), kind, rect(start * pps, f64::from(*top), ((end - start) * pps).max(1.0), f64::from(*height)))
                    .inside(format!("band:{name}"))
                    .with("name", Value::Text(label.clone()))
                    .with("number", Value::Num((n + 1) as f64)),
            );
        }
        if *name == "tempo" {
            for (kind, index, x, width) in laid.chips {
                let n = index.map_or(0, |index| index + 1);
                anchors.push(
                    Anchor::new(format!("band:tempo@{kind}:{n}"), format!("band@{kind}"), rect(*x, f64::from(*top) + 2.0, *width, f64::from(*height) - 4.0))
                        .inside("band:tempo")
                        .with("index", Value::Num(index.map_or(-1.0, |index| index as f64)))
                        .with("number", Value::Num(n as f64)),
                );
            }
        }
    }
    // The track panel's rows, and their page's hit areas (`@number`…).
    let (panel_w, rows) = (f64::from(laid.panel.0), laid.panel.1);
    let (empty_top, empty_h) = laid.empty;
    anchors.push(Anchor::new("tcp", "tcp", rect(-panel_w, 0.0, panel_w, f64::from(empty_top + empty_h))));
    for (track, top, height, targets) in rows {
        let row = format!("tcp:{}", track.0);
        let top = f64::from(*top);
        anchors.push(
            Anchor::new(row.clone(), "tcp-row", rect(-panel_w, top, panel_w, f64::from(*height)))
                .inside("tcp")
                .with("track", Value::Num(track.0 as f64))
                .with("name", Value::Text(name_of(*track)))
                .with("renaming", Value::Flag(laid.renaming == Some(*track))),
        );
        for (area, at) in targets {
            anchors.push(Anchor::new(format!("{row}@{area}"), format!("tcp-row@{area}"), rect(-panel_w + at.x0, top + at.y0, at.width(), at.height())).inside(row.clone()));
        }
    }
    anchors.push(Anchor::new("tcp-empty", "tcp-empty", rect(-panel_w, f64::from(empty_top), panel_w, f64::from(empty_h))).inside("tcp"));
    // Envelope lanes, and their page's hit areas (its foot), where the
    // pack's `lane.envelope` puts them (drawn a pixel taller, as the view
    // draws it).
    for envelope in laid.envelopes {
        let lane = format!("envelope:{}", envelope.id.0);
        let (top, height) = (f64::from(envelope.top), f64::from(envelope.height));
        anchors.push(
            Anchor::new(lane.clone(), "envelope-lane", rect(0.0, top, f64::from(laid.size.0), height))
                .with("envelope", Value::Num(envelope.id.0 as f64))
                .with("name", Value::Text(envelope.name.clone()))
                .with("track", Value::Num(envelope.track.0 as f64))
                .with("track_name", Value::Text(name_of(envelope.track))),
        );
        let values = ::theme::pages::Values::new().text("lane.name", &envelope.name);
        for (area, at) in look.pages.places("lane.envelope", (f64::from(laid.size.0), height + 1.0), &values).targets {
            anchors.push(Anchor::new(format!("{lane}@{area}"), format!("envelope-lane@{area}"), rect(at.x0, top + at.y0, at.width(), at.height())).inside(lane.clone()));
        }
        // Its points, 7 px boxes where they're drawn (the canvas's dots).
        for (n, (time, value)) in envelope.points.iter().enumerate() {
            let (x, y) = (f64::from(*time) * pps, top + 2.0 + (1.0 - f64::from(value.clamp(0.0, 1.0))) * (height - 4.0));
            anchors.push(Anchor::new(format!("{lane}@point:{}", n + 1), "envelope-lane@point", rect(x - 3.5, y - 3.5, 7.0, 7.0)).inside(lane.clone()).with("index", Value::Num((n + 1) as f64)));
        }
    }
    // Take lanes, stacked under their track's head (the view model's lane stack).
    for (track, lanes, areas) in laid.take_lanes {
        if let Some((top, height)) = row(*track) {
            let band = |n: usize| timeline_view_model::drag::lane_band(height, lanes.len(), n);
            for (n, lane) in lanes.iter().enumerate() {
                let (lane_top, each) = band(n);
                anchors.push(
                    Anchor::new(format!("take:{}:{}", track.0, lane.0), "take-lane", rect(0.0, top + lane_top, f64::from(laid.size.0), each))
                        .inside(format!("lane:{}", track.0))
                        .with("lane", Value::Num(lane.0 as f64))
                        .with("number", Value::Num((n + 1) as f64)),
                );
            }
            // Its comp's areas, on the lanes they take from.
            for (lane, start, end) in areas {
                anchors.push(
                    Anchor::new(format!("comp:{}:{lane}:{start}-{end}", track.0), "comp-area", rect(start * pps, top + band(*lane).0, ((end - start) * pps).max(1.0), band(*lane).1))
                        .inside(format!("lane:{}", track.0))
                        .with("lane", Value::Num(*lane as f64))
                        .with("number", Value::Num((*lane + 1) as f64)),
                );
            }
        }
    }
    // Each lane's track by its guid, worked out once (an item names its
    // track by guid).
    let by_guid: std::collections::HashMap<String, TrackId> = laid.rows.iter().filter_map(|(t, _, _)| *t).map(|t| (mixer_view_model::guid_of(t.into()), t)).collect();
    for item in laid.items {
        // Only near what's on screen: within half a view's width and height
        // of it (what a scroll reaches before the next publish). What's far
        // off isn't drawn; across is checked first, as it's the cheapest.
        let (x, w) = (item.position.as_seconds() * pps, (item.length.as_seconds() * pps).max(2.0));
        if !near_across(&visible, x, w) {
            continue;
        }
        // Its track by the lanes drawn (every track with a lane, a mixer
        // strip or not: a lighting track too), its colour by the strip's.
        let Some(id) = by_guid.get(&item.track_guid).copied() else { continue };
        let track = (id, colours.get(&id).copied().flatten());
        let Some((top, height)) = row(track.0) else { continue };
        let (mut y, mut h) = (top + 1.0, height - 3.0);
        if let (Some(lane), Some(own)) = (item.lane, laid.lanes.get(&item.track_guid)) {
            match laid.take_lanes.iter().find(|(shown, _, _)| *shown == id) {
                // Lanes too thin to read: what plays, the row's height (the canvas's rule).
                Some((_, order, _)) if timeline_view_model::drag::lane_stack(height, order.len()).1 < arrangement_canvas::LANE_MIN_PX => {
                    if !own.plays.contains(&lane) {
                        continue;
                    }
                }
                Some((_, order, _)) => {
                    let Some(n) = order.iter().position(|each| *each == lane) else { continue };
                    let (lane_top, each) = timeline_view_model::drag::lane_band(height, order.len(), n);
                    (y, h) = (top + lane_top + 1.0, (each - 2.0).max(1.0));
                }
                None if !own.plays.contains(&lane) => continue,
                None => {}
            }
        }
        if !near_down(&visible, y, h) {
            continue;
        }
        let id = format!("item:{}", item.guid);
        let media = (laid.media)(item);
        let mut anchor = Anchor::new(id.clone(), "item", rect(x, y, w, h))
            .inside(format!("lane:{}", track.0.0))
            .with("selected", Value::Flag(item.selected || timeline.presence.items.contains(&item.id)))
            .with("name", Value::Text(item.label.clone().unwrap_or_default()))
            .with("kind", Value::Text(item.kind.clone()))
            .with("start", Value::Num(item.position.as_seconds()))
            .with("length", Value::Num(item.length.as_seconds()))
            .with("track_name", Value::Text(name_of(track.0)));
        if let Some(offline) = media.offline.clone() {
            anchor = anchor.with("offline", Value::Text(offline));
        }
        let points = timeline_view_model::waveform::points_for(w as f32) as f64;
        if media.waveform {
            // As many points as its width draws.
            anchor = anchor.with("waveform", Value::Num(points));
        }
        anchors.push(anchor);
        if w < TARGETS_MIN_PX {
            continue;
        }
        // Its page's hit areas, where the pack puts them, and its waveform's
        // slot when one is drawn there: laid out again only when what they're
        // laid out from changed.
        let offline = media.offline.is_some() && !media.waveform;
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (&item.kind, &item.label, item.media.is_some(), item.muted, item.selected, track.1, offline, media.waveform).hash(&mut hasher);
            (w.to_bits(), h.to_bits(), item.fade_in.to_bits(), item.fade_out.to_bits(), laid.pixels_per_second.to_bits(), look_key).hash(&mut hasher);
            hasher.finish()
        };
        let laid_out = match kept_targets.remove(&id) {
            Some((was, laid_out)) if was == key => laid_out,
            _ => {
                let values = crate::arrangement_view::item_values(look, item, track.1, offline, laid.pixels_per_second);
                let page = crate::arrangement_view::item_page(&item.kind, item.media.is_some());
                let places = look.pages.places(page, (w, h), &values);
                let peaks = media.waveform.then(|| places.slots.iter().find(|(name, _, _)| name == "peaks").map(|(_, at, _)| *at)).flatten();
                std::sync::Arc::new((places.targets, peaks))
            }
        };
        for (area, at) in &laid_out.0 {
            anchors.push(Anchor::new(format!("{id}@{area}"), format!("item@{area}"), rect(x + at.x0, y + at.y0, at.width(), at.height())).inside(id.clone()));
        }
        if let Some(at) = laid_out.1 {
            anchors.push(Anchor::new(format!("{id}%peaks"), "item%peaks", rect(x + at.x0, y + at.y0, at.width(), at.height())).inside(id.clone()).with("points", Value::Num(points)));
        }
        targets_now.insert(id, (key, laid_out));
    }
    *laid.targets.borrow_mut() = targets_now;
    // This person's selection, razor areas and time selection.
    let selected: Vec<&Anchor> = anchors.iter().filter(|anchor| anchor.kind == "item" && anchor.flag("selected")).collect();
    if let Some(bounds) = selected.iter().map(|anchor| anchor.rect).reduce(|a, b| a.union(&b)) {
        anchors.push(Anchor::new("selection", "selection", bounds).with("items", Value::Num(selected.len() as f64)));
    }
    for (n, area) in timeline.presence.razor.iter().enumerate() {
        if let Some((top, height)) = row(area.track) {
            anchors.push(Anchor::new(format!("razor:{n}"), "razor", rect(area.range.start * pps, top, area.range.length() * pps, height)).inside(format!("lane:{}", area.track.0)));
        }
    }
    if let Some(range) = timeline.presence.time_selection {
        anchors.push(Anchor::new("time-selection", "time-selection", rect(range.start * pps, 0.0, range.length() * pps, f64::from(laid.size.1))));
    }
    let (vx, vy, vw, vh) = laid.visible;
    Geometry {
        view: "arrangement".into(),
        revision,
        size: (f64::from(laid.size.0), f64::from(laid.size.1)),
        visible: rect(f64::from(vx), f64::from(vy), f64::from(vw), f64::from(vh)),
        anchors,
        axes: vec![Axis { along: Along::X, unit: "seconds".into(), points: vec![(0.0, 0.0), (pps, 1.0)] }],
    }
}
