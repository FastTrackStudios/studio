//! A take marker belongs to its source. Show only the portion the item plays.
use audio_item::warp::Warp;
use item::{Item, TakeMarker};
use project::{ProjectState, lanes::Owner};

#[derive(Clone, Debug, PartialEq)]
pub struct TakeMark {
    pub from: f64,
    pub to: f64,
    pub name: String,
    pub color: Option<u32>,
}

pub(crate) fn shown(project: &ProjectState, item: &Item) -> Vec<TakeMark> {
    if item.takes.iter().all(|take| take.markers.is_empty()) {
        return Vec::new();
    }
    let mut marks = Vec::new();
    let mut draw = |lane, piece: &Item| {
        if let Some(take) = item.take(lane) {
            let warp = Warp::of(piece);
            marks.extend(take.markers.iter().filter_map(|mark| placed(piece, &warp, mark)));
        }
    };
    if let Some(takes) = project.compings.get(Owner::Item(item.id)) {
        for (lane, piece) in audio_item::comp::pieces_by_take(item, takes) {
            draw(lane, &piece);
        }
    } else if let Some(lane) = item.lane {
        draw(lane, item);
    }
    marks.sort_by(|a, b| a.from.total_cmp(&b.from));
    marks
}

fn placed(piece: &Item, warp: &Warp, mark: &TakeMarker) -> Option<TakeMark> {
    let (start, end) = warp.span(0.0, piece.length);
    let stop = mark.at + mark.length.unwrap_or_default().max(0.0);
    if mark.at > end || stop < start || (stop > mark.at && (stop == start || mark.at == end)) {
        return None;
    }
    // Invert the same curved stretch used by the waveform.
    let time = |source: f64| {
        if warp.markers.is_empty() {
            return piece.timeline_time(source).clamp(piece.position, piece.end());
        }
        let (mut left, mut right) = (0.0, piece.length);
        for _ in 0..48 {
            let middle = (left + right) / 2.0;
            if (warp.at(middle) < source) != warp.reversed.is_some() {
                left = middle;
            } else {
                right = middle;
            }
        }
        piece.position + left
    };
    let (a, b) = (time(mark.at), time(stop));
    Some(TakeMark {
        from: a.min(b),
        to: a.max(b),
        name: mark.name.clone(),
        color: mark.color,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use comping::LaneId;
    use item::{ItemId, Take, TakeMarkerId};
    use track::TrackId;

    #[test]
    fn take_marks_curve_with_the_waveform() {
        let mut item = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 10., 4.);
        let mut start = item::StretchMarker::new(0., 0.);
        start.slope = 0.5;
        item.stretch_markers = vec![start, item::StretchMarker::new(4., 8.)];
        let warp = Warp::of(&item);
        let mark = TakeMarker {
            id: TakeMarkerId(1),
            name: "phrase".into(),
            color: Some(42),
            at: 1.25,
            length: Some(4.),
        };
        let range = placed(&item, &warp, &mark).unwrap();
        assert!((range.from - 11.).abs() < 1e-8);
        assert!((range.to - 13.).abs() < 1e-8);
        assert_eq!((range.name, range.color), (mark.name, mark.color));
    }

    #[test]
    fn take_marks_follow_the_lane_trim_rate_and_reverse() {
        let mut item = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 10., 4.);
        item.rate = 2.;
        item.offset = 3.;
        item.lane = Some(LaneId(1));
        let mut take = Take::new(LaneId(1), 3., item.data.clone());
        let mark = |at, length| TakeMarker {
            id: TakeMarkerId(1),
            name: ":)".into(),
            color: Some(42),
            at,
            length,
        };
        take.markers = vec![mark(1., Some(2.)), mark(2., Some(5.)), mark(9., None), mark(12., None)];
        item.takes.push(take);
        let positions = |item: &Item| {
            shown(&ProjectState::default(), item)
                .into_iter()
                .map(|m| (m.from, m.to))
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&item), [(10., 12.), (13., 13.)]);
        item.reversed = true;
        assert_eq!(positions(&item), [(11., 11.), (12., 14.)]);
        item.lane = Some(LaneId(2));
        assert!(positions(&item).is_empty());
    }
}
