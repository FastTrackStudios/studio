//! The mark under a press and the bounds previewed until release.
use super::{Point, Scene};
use marker::{MarkId, MarkerAction};
use track::TrackId;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Track(TrackId),
    Promote(TrackId),
    /// What a best comp of the track is to listen for.
    BestComp(TrackId, comping::Listening),
    /// The stars of a take lane, and from how many a lane shows.
    Takes(TrackId, Option<comping::LaneId>),
    RowChoices(TrackId),
    RowDetails(TrackId),
    RemoveTracks(TrackId),
    Automation(mixer::StripId),
    Sends(track::TrackId),
    Control(TrackId, mixer_view_model::hit::Control),
    Curve(automation::EnvelopeId, f64),
    Slice {
        destination: Option<f64>,
        range: timeline::Range,
        top: f64,
        bottom: f64,
    },
    Point(automation::EnvelopeId, automation::PointId),
    Tempo(Option<tempo_map::TempoPointId>),
    Marker(MarkId),
    Region(MarkId),
    ItemProperties(Option<item::ItemId>),
    RegionContents(MarkId, Option<crate::contents::Operation>),
    /// A clip and the time pressed, on the grid.
    Clip(item::ItemId, f64),
    /// An empty lane and the time pressed.
    Lane(TrackId, f64),
    /// The items selected.
    Items,
    /// A place in the song with nothing on it, seconds.
    Place(f64),
}

impl Target {
    /// The marker or the section meant at `x` pixels into the song by
    /// something as wide as a finger (`reach` pixels either side): the
    /// nearest marker, else the section there.
    #[must_use]
    pub fn mark_near(scene: &Scene, x: f64, reach: f64) -> Option<Target> {
        let (scale, marks) = (scene.pixels_per_second, &scene.project.marks);
        let off = |at: f64| (at * scale - x).abs();
        let shown = |lane| scene.timeline.view.shows_mark_on(lane);
        let nearest = marks
            .markers()
            .iter()
            .filter(|m| shown(m.lane))
            .min_by(|a, b| off(a.at).total_cmp(&off(b.at)));
        let marker = nearest.filter(|marker| off(marker.at) <= reach);
        let within = |start: f64, end: f64| (start * scale..end * scale).contains(&x);
        marker.map(|marker| Target::Marker(marker.id)).or_else(|| {
            let mut regions = marks.regions().iter().rev().filter(|r| shown(r.lane));
            regions
                .find(|region| within(region.start, region.end))
                .map(|region| Target::Region(region.id))
        })
    }
}

#[derive(Clone, Copy)]
enum Part {
    Draw,
    Flag(MarkId),
    Start(MarkId, f64),
    Body(MarkId, f64),
    End(MarkId, f64),
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    part: Part,
    pub press: Point,
    from: f64,
}

impl Drag {
    pub fn hit(scene: &Scene, band: &str, press: Point) -> Option<Self> {
        let scale = scene.pixels_per_second;
        let marks = &scene.project.marks;
        let shown = |lane| scene.timeline.view.shows_mark_on(lane);
        match band {
            "markers" => marks.markers().iter().rev().filter(|m| shown(m.lane)).find_map(|m| {
                let dx = press.x - m.at * scale;
                (-5.0..=16.0 + 7.0 * m.name.chars().count() as f64).contains(&dx).then_some(Self {
                    press,
                    from: m.at,
                    part: Part::Flag(m.id),
                })
            }),
            "regions" => marks.regions().iter().rev().filter(|r| shown(r.lane)).find_map(|r| {
                let left = press.x - r.start * scale;
                let right = r.end * scale - press.x;
                if left.min(right) < -2.0 {
                    return None;
                }
                let edge = ((left + right) / 3.).min(6.);
                let (from, part) = if left <= edge {
                    (r.start, Part::Start(r.id, r.end))
                } else if right <= edge {
                    (r.end, Part::End(r.id, r.start))
                } else {
                    (r.start, Part::Body(r.id, r.end - r.start))
                };
                Some(Self { press, from, part })
            }),
            _ => None,
        }
    }

    pub fn draw(scene: &Scene, press: Point) -> Self {
        Self {
            part: Part::Draw,
            press,
            from: (press.x / scene.pixels_per_second).max(0.),
        }
    }

    pub fn selection(self, scene: &Scene) -> Option<timeline::Range> {
        let Part::Body(id, _) = self.part else { return None };
        let region = scene.project.marks.region(id)?;
        Some(timeline::Range {
            start: region.start,
            end: region.end,
        })
    }

    /// Keep the shared edge intact in both the preview and the undo step.
    pub fn changes(self, scene: &Scene, x: f64, held: tool::Held) -> Option<Vec<MarkerAction>> {
        let change = self.moved(scene, x, held)?;
        let mut changes = vec![change];
        if !held.alt
            && let Some(other) = self.neighbour(scene, &changes[0])
        {
            if let MarkerAction::SetRegionBounds { start, end, .. } = other
                && start >= end
            {
                return None;
            }
            changes.push(other);
        }
        // Check the final bounds of both sides, never the transient overlap
        // while the first half of a shared edge moves.
        let marks = &scene.project.marks;
        if let MarkerAction::SetRegionBounds { id, .. } = changes[0]
            && let Some(lane @ (chart_apply::SECTIONS_LANE | chart_apply::SONG_LANE)) = marks.region(id)?.lane
            && marks
                .lanes()
                .get(lane as usize)
                .is_some_and(|name| name.eq_ignore_ascii_case(chart_apply::LANE_NAMES[lane as usize]))
        {
            let bounds = |r: &marker::Region| {
                changes
                    .iter()
                    .find_map(|change| match change {
                        MarkerAction::SetRegionBounds { id, start, end } if *id == r.id => Some((*start, *end)),
                        _ => None,
                    })
                    .unwrap_or((r.start, r.end))
            };
            let song = marks.regions().iter().find(|r| r.lane == Some(chart_apply::SONG_LANE)).map(bounds);
            let mut parts: Vec<_> = marks
                .regions()
                .iter()
                .filter(|r| r.lane == Some(chart_apply::SECTIONS_LANE))
                .map(bounds)
                .collect();
            parts.sort_by(|a, b| a.0.total_cmp(&b.0));
            if parts.windows(2).any(|pair| pair[0].1 > pair[1].0)
                || song.is_some_and(|(a, b)| parts.iter().any(|&(start, end)| start < a || end > b))
            {
                return None;
            }
        }
        Some(changes)
    }

    fn neighbour(self, scene: &Scene, change: &MarkerAction) -> Option<MarkerAction> {
        let MarkerAction::SetRegionBounds { id, start, end } = *change else {
            return None;
        };
        let marks = &scene.project.marks;
        let lane = marks.region(id)?.lane;
        let mut others = marks.regions().iter().filter(|r| r.id != id && r.lane == lane);
        match self.part {
            Part::Start(..) => others.find(|r| r.end == self.from).map(|r| MarkerAction::SetRegionBounds {
                id: r.id,
                start: r.start,
                end: start,
            }),
            Part::End(..) => others.find(|r| r.start == self.from).map(|r| MarkerAction::SetRegionBounds {
                id: r.id,
                start: end,
                end: r.end,
            }),
            _ => None,
        }
    }

    pub fn target(self) -> Option<Target> {
        match self.part {
            Part::Draw => None,
            Part::Flag(id) => Some(Target::Marker(id)),
            Part::Start(id, _) | Part::Body(id, _) | Part::End(id, _) => Some(Target::Region(id)),
        }
    }

    fn moved(self, scene: &Scene, x: f64, held: tool::Held) -> Option<MarkerAction> {
        let dx = x - self.press.x;
        if dx.abs() < 3.0 {
            return None;
        }
        let snap = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), held.shift);
        if matches!(self.part, Part::Draw) {
            let a = snap.time(self.from);
            let b = snap.time((x / scene.pixels_per_second).max(0.));
            return (a != b).then(|| MarkerAction::AddRegion {
                region: marker::Region::new(next(&scene.project.marks), a.min(b), a.max(b), ""),
            });
        }
        let at = snap.place(self.from, self.from + dx / scene.pixels_per_second);
        if at == self.from {
            return None;
        }
        Some(match self.part {
            Part::Flag(id) if held.ctrl || held.meta => MarkerAction::AddMarker {
                marker: marker::Marker {
                    id: next(&scene.project.marks),
                    at,
                    number: None,
                    ..scene.project.marks.marker(id)?.clone()
                },
            },
            Part::Flag(id) => MarkerAction::MoveMarker { id, at },
            Part::Body(id, len) => MarkerAction::SetRegionBounds {
                id,
                start: at,
                end: at + len,
            },
            Part::Start(id, end) if at < end => MarkerAction::SetRegionBounds { id, start: at, end },
            Part::End(id, start) if at > start => MarkerAction::SetRegionBounds { id, start, end: at },
            _ => return None,
        })
    }
}

pub(crate) fn next(marks: &marker::Marks) -> MarkId {
    MarkId(
        marks
            .markers()
            .iter()
            .map(|m| m.id.0)
            .chain(marks.regions().iter().map(|r| r.id.0))
            .max()
            .unwrap_or(0)
            + 1,
    )
}
