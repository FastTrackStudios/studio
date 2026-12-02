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

/// The lanes as this window lays them out, and what's in them.
pub(crate) struct Laid<'a> {
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: &'a [(Option<TrackId>, f32, f32)],
    /// Each track's id and colour (its items' colour when they have none).
    pub colours: &'a [(TrackId, Option<u32>)],
    pub items: &'a [ItemRow],
    /// Each track whose take lanes show, and its lanes top first (they
    /// share its row's height equally).
    pub take_lanes: &'a [(TrackId, Vec<comping::LaneId>)],
    pub pixels_per_second: f32,
    /// Each envelope lane: its envelope, top, height and name.
    pub envelopes: &'a [(automation::EnvelopeId, f32, f32, String)],
    /// The track panel, left of the lanes (x negative): its width, and each
    /// row's track, top, height and its page's hit areas.
    pub panel: (f32, &'a [(TrackId, f32, f32, Vec<(String, kurbo::Rect)>)]),
    /// The ruler, above the lanes: its top (negative) and height.
    pub ruler: (f32, f32),
    /// The content's size, and what's on screen of it.
    pub size: (f32, f32),
    pub visible: (f32, f32, f32, f32),
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// The arrangement's geometry, revision `revision`.
pub(crate) fn publish(look: &Look, timeline: &Timeline, laid: &Laid<'_>, revision: u64) -> Geometry {
    let pps = f64::from(laid.pixels_per_second);
    let row = |track: TrackId| laid.rows.iter().find(|(t, _, _)| *t == Some(track)).map(|(_, top, height)| (f64::from(*top), f64::from(*height)));
    let mut anchors = Vec::new();
    for (track, top, height) in laid.rows {
        if let Some(track) = track {
            anchors.push(Anchor::new(format!("lane:{}", track.0), "lane", rect(0.0, f64::from(*top), f64::from(laid.size.0), f64::from(*height))).with("track", Value::Num(track.0 as f64)));
        }
    }
    let (ruler_top, ruler_h) = laid.ruler;
    anchors.push(Anchor::new("ruler", "ruler", rect(0.0, f64::from(ruler_top), f64::from(laid.size.0), f64::from(ruler_h))));
    // The track panel's rows, and their page's hit areas (`@number`…).
    let (panel_w, rows) = (f64::from(laid.panel.0), laid.panel.1);
    for (track, top, height, targets) in rows {
        let row = format!("tcp:{}", track.0);
        let top = f64::from(*top);
        anchors.push(Anchor::new(row.clone(), "tcp-row", rect(-panel_w, top, panel_w, f64::from(*height))).with("track", Value::Num(track.0 as f64)));
        for (area, at) in targets {
            anchors.push(Anchor::new(format!("{row}@{area}"), format!("tcp-row@{area}"), rect(-panel_w + at.x0, top + at.y0, at.width(), at.height())).inside(row.clone()));
        }
    }
    // Envelope lanes, and their page's hit areas (its foot), where the
    // pack's `lane.envelope` puts them (drawn a pixel taller, as the view
    // draws it).
    for (id, top, height, name) in laid.envelopes {
        let lane = format!("envelope:{}", id.0);
        let (top, height) = (f64::from(*top), f64::from(*height));
        anchors.push(Anchor::new(lane.clone(), "envelope-lane", rect(0.0, top, f64::from(laid.size.0), height)).with("envelope", Value::Num(id.0 as f64)));
        let values = ::theme::pages::Values::new().text("lane.name", name);
        for (area, at) in look.pages.places("lane.envelope", (f64::from(laid.size.0), height + 1.0), &values).targets {
            anchors.push(Anchor::new(format!("{lane}@{area}"), format!("envelope-lane@{area}"), rect(at.x0, top + at.y0, at.width(), at.height())).inside(lane.clone()));
        }
    }
    // Take lanes, each a share of its track's row.
    for (track, lanes) in laid.take_lanes {
        if let Some((top, height)) = row(*track) {
            let each = height / lanes.len().max(1) as f64;
            for (n, lane) in lanes.iter().enumerate() {
                anchors.push(
                    Anchor::new(format!("take:{}:{}", track.0, lane.0), "take-lane", rect(0.0, top + each * n as f64, f64::from(laid.size.0), each))
                        .inside(format!("lane:{}", track.0))
                        .with("lane", Value::Num(lane.0 as f64)),
                );
            }
        }
    }
    for item in laid.items {
        // Its track by the lanes drawn (every track with a lane, a mixer
        // strip or not: a lighting track too), its colour by the strip's.
        let Some(id) = laid.rows.iter().filter_map(|(t, _, _)| *t).find(|t| mixer_view_model::guid_of((*t).into()) == item.track_guid) else { continue };
        let track = (id, laid.colours.iter().find(|(c, _)| *c == id).and_then(|(_, colour)| *colour));
        let Some((top, height)) = row(track.0) else { continue };
        let (x, w) = (item.position.as_seconds() * pps, (item.length.as_seconds() * pps).max(2.0));
        let (y, h) = (top + 1.0, height - 3.0);
        let id = format!("item:{}", item.guid);
        anchors.push(
            Anchor::new(id.clone(), "item", rect(x, y, w, h))
                .inside(format!("lane:{}", track.0.0))
                .with("selected", Value::Flag(item.selected))
                .with("name", Value::Text(item.label.clone().unwrap_or_default()))
                .with("kind", Value::Text(item.kind.clone()))
                .with("start", Value::Num(item.position.as_seconds()))
                .with("length", Value::Num(item.length.as_seconds())),
        );
        // Its page's hit areas, where the pack puts them.
        let values = crate::arrangement_view::item_values(look, item, track.1, false, laid.pixels_per_second);
        let page = crate::arrangement_view::item_page(&item.kind, item.media.is_some());
        for (area, at) in look.pages.places(page, (w, h), &values).targets {
            anchors.push(Anchor::new(format!("{id}@{area}"), format!("item@{area}"), rect(x + at.x0, y + at.y0, at.width(), at.height())).inside(id.clone()));
        }
    }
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
