//! Tempo band gestures. Keep the point handle until the edit is committed.
use crate::Edit;
use tempo_map::{TempoAction, TempoMap, TempoPointId, TempoShape};
use tool::Point;

pub fn nearest_bar(map: &TempoMap, seconds: f64) -> f64 {
    let here = map.bar_at(time::Seconds(seconds.max(0.0)));
    let start = |bar| {
        map.seconds_at_bar(tempo_map::BarPosition {
            bar,
            beat: 1,
            fraction: 0.0,
        })
        .0
    };
    let a = start(here.bar);
    let b = start(here.bar.saturating_add(1));
    if seconds - a < b - seconds { a } else { b }
}

#[derive(Clone, Copy)]
pub struct Drag {
    pub id: TempoPointId,
    pub press: Point,
    pub curve: bool,
}

fn edit(action: TempoAction) -> Edit {
    Edit::Project(project::ProjectAction::Tempo(action))
}

impl Drag {
    pub fn change(self, map: &TempoMap, at: Point, scale: f64) -> Option<(Edit, String)> {
        let i = map.point_index(self.id)?;
        let point = map.points()[i];
        let index = i as u32;
        let (dx, dy) = (at.x - self.press.x, self.press.y - at.y);
        if dx.abs().max(dy.abs()) < 3.0 {
            return None;
        }
        if self.curve {
            map.points().get(i + 1)?;
            let tension = (point.tension + dy / 80.0).clamp(-1.0, 1.0);
            return Some((
                edit(TempoAction::SetPointShape {
                    index,
                    shape: TempoShape::Bezier,
                    tension,
                }),
                format!("Curve {tension:+.2}"),
            ));
        }
        if dy.abs() > dx.abs() {
            let bpm = (point.bpm + dy * 0.5).clamp(tempo_map::MIN_BPM, tempo_map::MAX_BPM);
            return Some((super::set_tempo(Some(i), bpm), format!("{bpm:.1} BPM")));
        }
        let at = point.at + dx / scale;
        if !at.is_finite()
            || at <= tempo_map::SAME_TIME
            || point.at <= tempo_map::SAME_TIME
            || i > 0 && map.points()[i - 1].at + tempo_map::SAME_TIME >= at
            || map.points().get(i + 1).is_some_and(|next| at + tempo_map::SAME_TIME >= next.at)
        {
            return None;
        }
        Some((edit(TempoAction::MoveTempoPoint { index, at }), format!("{at:.3} s")))
    }
}

pub fn choices(map: &TempoMap, id: TempoPointId) -> Vec<(&'static str, Edit)> {
    let Some(i) = map.point_index(id) else { return Vec::new() };
    let index = i as u32;
    let mut rows = Vec::new();
    if i + 1 < map.points().len() {
        for (label, shape) in [
            ("Hold tempo", TempoShape::Hold),
            ("Linear ramp", TempoShape::Linear),
            ("Curved ramp", TempoShape::Bezier),
        ] {
            rows.push((
                label,
                edit(TempoAction::SetPointShape {
                    index,
                    shape,
                    tension: 0.0,
                }),
            ));
        }
    }
    if map.points()[i].at > tempo_map::SAME_TIME {
        rows.push(("Delete tempo point", edit(TempoAction::RemoveTempoPoint { index })));
    }
    rows
}

/// Keep the latest eight intervals. A long pause starts a new series.
#[derive(Clone, Default)]
pub struct Taps {
    last: Option<f64>,
    gaps: Vec<f64>,
}

impl Taps {
    pub fn tap(&mut self, now: f64) -> Option<f64> {
        let gap = now - self.last.replace(now)?;
        if !(0.0..=2.0).contains(&gap) {
            self.gaps.clear();
            return None;
        }
        if gap < 60.0 / tempo_map::MAX_BPM {
            self.last = Some(now - gap);
            return None;
        }
        if let Some(middle) = self.median()
            && (gap - middle).abs() > middle * 0.25
        {
            return None;
        }
        if self.gaps.len() == 8 {
            self.gaps.remove(0);
        }
        self.gaps.push(gap);
        self.median().map(|gap| 60.0 / gap)
    }

    fn median(&self) -> Option<f64> {
        let mut gaps = self.gaps.clone();
        gaps.sort_unstable_by(f64::total_cmp);
        let middle = gaps.len() / 2;
        Some((*gaps.get(middle)? + gaps[(gaps.len() - 1) / 2]) * 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempo_map::{TempoPoint, TimeSignature};

    #[test]
    fn taps_reject_an_outlier_and_start_again_after_a_pause() {
        let mut taps = Taps::default();
        assert_eq!(taps.tap(0.0), None);
        assert_eq!(taps.tap(0.5), Some(120.0));
        assert_eq!(taps.tap(1.3), None);
        assert_eq!(taps.tap(1.8), Some(120.0));
        assert_eq!(taps.tap(4.0), None);
        assert_eq!(taps.tap(5.0), Some(60.0));
    }

    #[test]
    fn signature_at_a_partial_bar_starts_a_new_bar() {
        let mut change = TempoPoint::new(1.25, 120.0);
        change.signature = Some(TimeSignature::new(3, 4));
        let map = TempoMap::from_points(120.0, TimeSignature::COMMON, [change]);
        assert_eq!(nearest_bar(&map, 1.1), 1.25);
        assert_eq!(nearest_bar(&map, 2.6), 2.75);
    }

    #[test]
    fn moving_and_bending_a_point_never_edits_a_replacement() {
        let map = TempoMap::from_points(
            120.0,
            TimeSignature::COMMON,
            [TempoPoint::new(1.0, 110.0), TempoPoint::new(3.0, 90.0)],
        );
        let drag = Drag {
            id: map.point_id(0).unwrap(),
            press: Point { x: 100.0, y: 0.0 },
            curve: false,
        };
        let change = |x, y, curve| Drag { curve, ..drag }.change(&map, Point { x, y }, 100.0).map(|(edit, _)| edit);
        assert_eq!(
            change(150.0, 0.0, false),
            Some(edit(TempoAction::MoveTempoPoint { index: 0, at: 1.5 }))
        );
        assert_eq!(change(300.0, 0.0, false), None);
        assert_eq!(
            change(100.0, -40.0, true),
            Some(edit(TempoAction::SetPointShape {
                index: 0,
                shape: TempoShape::Bezier,
                tension: 0.5
            }))
        );
        let deleted = map.apply(&TempoAction::RemoveTempoPoint { index: 0 }).unwrap();
        let replaced = deleted.apply(&TempoAction::SetTempoAt { at: 1.0, bpm: 100.0 }).unwrap();
        assert!(choices(&replaced, drag.id).is_empty());
    }
}
