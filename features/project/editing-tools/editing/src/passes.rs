//! One detection per set of simultaneous recordings. Only the playing
//! partition lives in EditGroup::events, so edits never target another pass.
use crate::{EditGroup, Editing, Event, service::source_of};
use alloc::{string::String, sync::Arc, vec::Vec};
use comping::Comping;
use item::{Item, ItemId, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recording {
    pub track: TrackId,
    pub source: String,
    pub start: f64,
    pub end: f64,
    pub offset: f64,
    pub rate: f64,
}

impl Recording {
    #[must_use]
    pub fn of(item: &Item) -> Option<Self> {
        Some(Self {
            track: item.track,
            source: source_of(item)?.into(),
            start: item.position,
            end: item.end(),
            offset: item.offset,
            rate: item.rate,
        })
    }

    #[must_use]
    pub fn holds(&self, event: &Event) -> bool {
        let at = event.found_at.unwrap_or(event.at);
        self.source == event.take.0 && self.start <= at && at < self.end
    }

    #[must_use]
    pub fn matches(&self, item: &Item) -> bool {
        self.track == item.track
            && source_of(item) == Some(&self.source)
            && self.rate == item.rate
            && (item.offset - self.offset - (item.position - self.start) * self.rate).abs() < 1e-5
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pass {
    pub ranges: Vec<Recording>,
    pub settings: String,
    /// Every class over the full source, including silent sections.
    pub complete: bool,
    pub waiting: Arc<Vec<Event>>,
}

impl EditGroup {
    /// Exchange just the strokes whose own recording entered or left the comp.
    pub fn select_pass(&mut self, track: TrackId, pieces: &[Item], edit: &[comping::Segment]) {
        for pass in &mut self.passes {
            for range in pass.ranges.iter().filter(|r| r.track == track) {
                let plays = |e: &Event| {
                    let at = e.found_at.unwrap_or(e.at);
                    if edit.iter().any(|s| s.start <= at && at < s.end) {
                        return None;
                    }
                    Some(pieces.iter().any(|i| i.position <= at && at < i.end() && range.matches(i)))
                };
                let leaving = |e: &Event| range.holds(e) && plays(e) == Some(false);
                let entering = |e: &Event| range.holds(e) && plays(e) == Some(true);
                if !self.events.iter().any(leaving) && !pass.waiting.iter().any(entering) {
                    continue;
                }
                let waiting = Arc::make_mut(&mut pass.waiting);
                self.events.extend(waiting.extract_if(.., |e| entering(e)));
                waiting.extend(self.events.extract_if(.., |e| leaving(e)));
                waiting.sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
            }
        }
        self.sort();
    }
}

impl Editing {
    /// Reselect on a track lane swipe or an item's own take change.
    pub fn select_pass<'a>(
        &mut self,
        track: TrackId,
        items: &Items,
        lanes: Option<&Comping>,
        takes: impl Fn(ItemId) -> Option<&'a Comping>,
    ) {
        if !self
            .groups
            .iter()
            .any(|g| !g.passes.is_empty() && g.tracks.iter().any(|t| t.track == track))
        {
            return;
        }
        let segments = lanes.map(Comping::segments).unwrap_or_default();
        let mut pieces = Vec::new();
        for item in items.on(track) {
            let mut add = |piece: Item| {
                if piece.lane.is_none() {
                    pieces.push(piece);
                    return;
                }
                for s in &segments {
                    if Some(s.lane) == piece.lane && piece.position < s.end && s.start < piece.end() {
                        let mut part = piece.clone();
                        part.cut_to(piece.position.max(s.start), piece.end().min(s.end));
                        pieces.push(part);
                    }
                }
            };
            if let Some(stack) = takes(item.id) {
                for s in stack.segments() {
                    let (offset, data) = item.content(s.lane);
                    let mut part = Item {
                        offset,
                        data: data.clone(),
                        ..item.clone()
                    };
                    let (a, b) = item.timeline_span(s.start, s.end);
                    if a < part.end() && b > part.position {
                        part.cut_to(a.max(part.position), b.min(part.end()));
                        add(part);
                    }
                }
            } else {
                add(item.clone());
            }
        }
        for group in Arc::make_mut(&mut self.groups) {
            if let Some(mic) = group.tracks.iter().find(|t| t.track == track) {
                let edit = segments
                    .iter()
                    .filter(|s| mic.lanes.is_some_and(|l| l.edit == s.lane))
                    .cloned()
                    .collect::<Vec<_>>();
                group.select_pass(track, &pieces, &edit);
            }
        }
    }
}
