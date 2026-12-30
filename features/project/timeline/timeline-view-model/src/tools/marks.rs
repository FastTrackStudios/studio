//! The mark under a press and the bounds previewed until release.
use super::{Point, Scene};
use marker::{MarkId, MarkerAction};
use track::TrackId;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Track(TrackId),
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
    Marker(MarkId),
    Region(MarkId),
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
        let nearest = marks.markers().iter().min_by(|a, b| off(a.at).total_cmp(&off(b.at)));
        let marker = nearest.filter(|marker| off(marker.at) <= reach);
        let within = |start: f64, end: f64| (start * scale..end * scale).contains(&x);
        marker.map(|marker| Target::Marker(marker.id)).or_else(|| {
            let mut regions = marks.regions().iter().rev();
            regions
                .find(|region| within(region.start, region.end))
                .map(|region| Target::Region(region.id))
        })
    }
}

#[derive(Clone, Copy)]
enum Part {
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
        match band {
            "markers" => marks.markers().iter().rev().find_map(|m| {
                let dx = press.x - m.at * scale;
                (-5.0..=16.0 + 7.0 * m.name.chars().count() as f64).contains(&dx).then_some(Self {
                    press,
                    from: m.at,
                    part: Part::Flag(m.id),
                })
            }),
            "regions" => marks.regions().iter().rev().find_map(|r| {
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

    pub fn target(self) -> Target {
        match self.part {
            Part::Flag(id) => Target::Marker(id),
            Part::Start(id, _) | Part::Body(id, _) | Part::End(id, _) => Target::Region(id),
        }
    }

    pub fn moved(self, scene: &Scene, x: f64, free: bool) -> Option<MarkerAction> {
        let dx = x - self.press.x;
        if dx.abs() < 3.0 {
            return None;
        }
        let snap = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), free);
        let at = snap.place(self.from, self.from + dx / scene.pixels_per_second);
        if at == self.from {
            return None;
        }
        Some(match self.part {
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
