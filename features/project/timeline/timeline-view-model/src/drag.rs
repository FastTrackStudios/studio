//! Pressing, dragging and letting go in the arrangement's lanes, as the
//! action each asks for: an item moved along the timeline (and to another
//! track), an item's edge trimmed, a stretch of time selected, a comp area
//! swiped on a lane; the selected items split at the edit cursor; the zoom
//! changed about the pointer.
//!
//! The view says where the pointer is ([`PointerAt`], and the lane under it
//! on a track whose lanes are shown); [`press`] decides what was grabbed,
//! [`release`] what letting go there asks for. Nothing happens while the
//! pointer moves: one gesture, one action, one undo step.

use comping::{Area, CompId, CompingAction, LaneId};
use item::{ItemAction, ItemId};
use project::{ProjectState, lanes::LaneAction, lanes::Owner};
use timeline::{MAX_ZOOM, MIN_ZOOM, Range, Timeline, TimelineAction, View};
use track::TrackId;

use crate::Edit;
use crate::gesture::{PointerAt, ZOOM_RANGE};

/// How close to an item's edge a press trims it instead of moving it, in pixels.
pub const EDGE_PX: f64 = 6.0;

/// The shortest an item is trimmed to, and the shortest stretch a drag
/// selects or swipes, in seconds.
pub const SHORTEST: f64 = 0.01;

/// Which edge of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEdge {
    Start,
    End,
}

/// What a press in the lanes took hold of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    /// An item's body: it moves with the pointer, `offset` seconds behind it.
    Move { item: ItemId, track: TrackId, position: f64, offset: f64 },
    /// An item's edge: it follows the pointer, the other stays.
    Trim { item: ItemId, edge: ItemEdge, start: f64, end: f64 },
    /// Empty lane space: a stretch of time from `from`.
    Range { from: f64 },
    /// A lane of a track whose lanes are shown: an area of `comp` on `lane`
    /// from `from`.
    Swipe { track: TrackId, comp: CompId, lane: LaneId, from: f64 },
}

/// What a press at `at` takes hold of, at `pixels_per_second`. `lane` is
/// the lane under the pointer when its track's lanes are shown. An item
/// under the pointer is grabbed by its body or, within [`EDGE_PX`] of an
/// edge, by that edge (the last drawn, on top, wins); a lane with a comp
/// to swipe into is swiped; anywhere else in a track's lane selects time.
/// Nothing over no track.
pub fn press(project: &ProjectState, at: PointerAt, lane: Option<LaneId>, pixels_per_second: f64) -> Option<Grab> {
    let track = at.track?;
    if let Some(lane) = lane {
        let comping = project.comping(Owner::Track(track));
        let comp = comping.active_comp().or_else(|| comping.comps().first()).map(|comp| comp.id);
        if let Some(comp) = comp {
            return Some(Grab::Swipe { track, comp, lane, from: at.seconds });
        }
    }
    let near = EDGE_PX / pixels_per_second.max(f64::EPSILON);
    let hit = project
        .items
        .all()
        .iter()
        .rev()
        .find(|item| item.track == track && at.seconds >= item.position - near && at.seconds <= item.end() + near);
    Some(match hit {
        Some(item) if (at.seconds - item.position).abs() <= near => Grab::Trim { item: item.id, edge: ItemEdge::Start, start: item.position, end: item.end() },
        Some(item) if (at.seconds - item.end()).abs() <= near => Grab::Trim { item: item.id, edge: ItemEdge::End, start: item.position, end: item.end() },
        Some(item) => Grab::Move { item: item.id, track: item.track, position: item.position, offset: at.seconds - item.position },
        None => Grab::Range { from: at.seconds },
    })
}

/// What letting go of `grab` at `at` asks for: none when nothing changed
/// (a click, which the view's click handlers answer).
pub fn release(grab: Grab, at: PointerAt) -> Option<Edit> {
    let edit: Edit = match grab {
        Grab::Move { item, track, position, offset } => {
            let to = (at.seconds - offset).max(0.0);
            let onto = at.track.unwrap_or(track);
            if to == position && onto == track {
                return None;
            }
            ItemAction::MoveItem { id: item, track: onto, position: to }.into_edit()
        }
        Grab::Trim { item, edge, start, end } => {
            let (start, end) = match edge {
                ItemEdge::Start => (at.seconds.clamp(0.0, end - SHORTEST), end),
                ItemEdge::End => (start, at.seconds.max(start + SHORTEST)),
            };
            ItemAction::TrimItem { id: item, start, end }.into_edit()
        }
        Grab::Range { from } => {
            let range = stretch(from, at.seconds)?;
            TimelineAction::SetTimeSelection { range: Some(range) }.into()
        }
        Grab::Swipe { track, comp, lane, from } => {
            let Range { start, end } = stretch(from, at.seconds)?;
            let action = CompingAction::AddCompArea { comp, area: Area::new(start, end, lane) };
            Edit::Project(LaneAction { owner: Owner::Track(track), action }.into())
        }
    };
    Some(edit)
}

/// From `a` to `b`, whichever comes first, never before the start; none
/// when it's shorter than [`SHORTEST`].
fn stretch(a: f64, b: f64) -> Option<Range> {
    let (start, end) = (a.min(b).max(0.0), a.max(b).max(0.0));
    (end - start >= SHORTEST).then_some(Range { start, end })
}

trait IntoEdit {
    fn into_edit(self) -> Edit;
}

impl IntoEdit for ItemAction {
    fn into_edit(self) -> Edit {
        Edit::Project(self.into())
    }
}

/// The lane under `y` pixels into a track's row `row_h` tall, its `lanes`
/// sharing the height equally, top first.
pub fn lane_at(y: f64, row_h: f64, lanes: &[LaneId]) -> Option<LaneId> {
    if lanes.is_empty() || !(0.0..row_h).contains(&y) {
        return None;
    }
    let each = row_h / lanes.len() as f64;
    lanes.get((y / each) as usize).copied()
}

/// Split every selected item the edit cursor is inside, at the cursor
/// (REAPER's `S`): one split each, the second part a new id past every
/// item's.
pub fn split_selected(project: &ProjectState, timeline: &Timeline) -> Vec<Edit> {
    let at = timeline.presence.edit_cursor;
    let mut next = project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0);
    timeline
        .presence
        .items
        .iter()
        .filter_map(|id| project.items.get(*id))
        .filter(|item| at > item.position && at < item.end())
        .map(|item| {
            next += 1;
            ItemAction::SplitItem { id: item.id, at, new_id: ItemId(next) }.into_edit()
        })
        .collect()
}

/// Zoom by `factor` keeping `at` seconds under the pointer, the zoom kept
/// inside [`ZOOM_RANGE`]: a factor that would leave it is cut to reach the
/// edge.
pub fn zoom_around(view: &View, factor: f64, at: f64) -> Edit {
    let zoom = (view.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1).clamp(MIN_ZOOM, MAX_ZOOM);
    TimelineAction::ZoomAround { factor: zoom / view.zoom, at: at.max(0.0) }.into()
}

#[cfg(test)]
mod tests {
    use comping::Lane;
    use item::Item;
    use project::ProjectAction;
    use track::{Track, TrackAction};

    use super::*;

    const GUITAR: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);
    const RIFF: ItemId = ItemId(10);
    const COMP: CompId = CompId(1);
    const TAKE_2: LaneId = LaneId(2);
    /// 100 pixels a second: an edge is grabbed within 0.06 s.
    const PPS: f64 = 100.0;

    fn project() -> ProjectState {
        let on_guitar = |action| ProjectAction::from(LaneAction { owner: Owner::Track(GUITAR), action });
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack { track: Track::new(GUITAR, "Guitar") }.into(),
            TrackAction::AddTrack { track: Track::new(BASS, "Bass") }.into(),
            ItemAction::AddItem { item: Item::new(RIFF, GUITAR, "audio", 2.0, 4.0) }.into(),
            on_guitar(CompingAction::AddLane { lane: Lane::new(LaneId(1), "Take 1"), at: None }),
            on_guitar(CompingAction::AddLane { lane: Lane::new(TAKE_2, "Take 2"), at: None }),
            on_guitar(CompingAction::CreateComp { id: COMP, name: "Comp".into() }),
        ];
        ProjectState::default().apply_all(&actions).expect("builds")
    }

    fn at(seconds: f64, track: TrackId) -> PointerAt {
        PointerAt { seconds, track: Some(track) }
    }

    #[test]
    fn a_body_dragged_moves_the_item_keeping_where_it_was_held() {
        let grab = press(&project(), at(3.0, GUITAR), None, PPS).expect("grabs");
        assert!(matches!(grab, Grab::Move { item: RIFF, .. }));
        assert_eq!(release(grab, at(5.5, BASS)), Some(ItemAction::MoveItem { id: RIFF, track: BASS, position: 4.5 }.into_edit()));
    }

    #[test]
    fn a_body_let_go_where_it_was_asks_for_nothing() {
        let grab = press(&project(), at(3.0, GUITAR), None, PPS).expect("grabs");
        assert_eq!(release(grab, at(3.0, GUITAR)), None, "a click: the click selects");
    }

    #[test]
    fn an_item_is_never_moved_before_the_start() {
        let grab = press(&project(), at(3.0, GUITAR), None, PPS).expect("grabs");
        assert_eq!(release(grab, at(0.5, GUITAR)), Some(ItemAction::MoveItem { id: RIFF, track: GUITAR, position: 0.0 }.into_edit()));
    }

    #[test]
    fn an_edge_dragged_trims_that_edge() {
        let start = press(&project(), at(2.03, GUITAR), None, PPS).expect("grabs");
        assert!(matches!(start, Grab::Trim { edge: ItemEdge::Start, .. }));
        assert_eq!(release(start, at(2.5, GUITAR)), Some(ItemAction::TrimItem { id: RIFF, start: 2.5, end: 6.0 }.into_edit()));
        let end = press(&project(), at(5.96, GUITAR), None, PPS).expect("grabs");
        assert_eq!(release(end, at(7.0, GUITAR)), Some(ItemAction::TrimItem { id: RIFF, start: 2.0, end: 7.0 }.into_edit()));
    }

    #[test]
    fn an_edge_is_never_dragged_past_the_other() {
        let end = press(&project(), at(6.0, GUITAR), None, PPS).expect("grabs");
        assert_eq!(release(end, at(1.0, GUITAR)), Some(ItemAction::TrimItem { id: RIFF, start: 2.0, end: 2.0 + SHORTEST }.into_edit()));
    }

    #[test]
    fn empty_lane_dragged_either_way_selects_that_time() {
        let grab = press(&project(), at(9.0, BASS), None, PPS).expect("grabs");
        assert_eq!(grab, Grab::Range { from: 9.0 });
        let wanted: Edit = TimelineAction::SetTimeSelection { range: Some(Range { start: 7.0, end: 9.0 }) }.into();
        assert_eq!(release(grab, at(7.0, BASS)), Some(wanted));
        assert_eq!(release(grab, at(9.0, BASS)), None, "a click selects no time");
    }

    #[test]
    fn a_shown_lane_dragged_swipes_an_area_into_the_comp() {
        let grab = press(&project(), at(1.0, GUITAR), Some(TAKE_2), PPS).expect("grabs");
        let action = CompingAction::AddCompArea { comp: COMP, area: Area::new(1.0, 3.0, TAKE_2) };
        assert_eq!(release(grab, at(3.0, GUITAR)), Some(Edit::Project(LaneAction { owner: Owner::Track(GUITAR), action }.into())));
    }

    #[test]
    fn a_lane_with_no_comp_selects_time_instead() {
        let grab = press(&project(), at(9.0, BASS), Some(TAKE_2), PPS).expect("grabs");
        assert_eq!(grab, Grab::Range { from: 9.0 });
    }

    #[test]
    fn nothing_is_grabbed_over_no_track() {
        assert_eq!(press(&project(), PointerAt { seconds: 1.0, track: None }, None, PPS), None);
    }

    #[test]
    fn a_lane_is_its_share_of_the_row() {
        let lanes = [LaneId(1), LaneId(2)];
        assert_eq!(lane_at(10.0, 60.0, &lanes), Some(LaneId(1)));
        assert_eq!(lane_at(45.0, 60.0, &lanes), Some(LaneId(2)));
        assert_eq!(lane_at(70.0, 60.0, &lanes), None);
        assert_eq!(lane_at(10.0, 60.0, &[]), None);
    }

    #[test]
    fn split_cuts_each_selected_item_under_the_cursor() {
        let timeline = [TimelineAction::SelectItems { items: vec![RIFF], how: timeline::Pick::Only }, TimelineAction::SetEditCursor { at: 3.0 }]
            .iter()
            .try_fold(Timeline::default(), |timeline, action| timeline.apply(action))
            .expect("selects");
        assert_eq!(split_selected(&project(), &timeline), [ItemAction::SplitItem { id: RIFF, at: 3.0, new_id: ItemId(11) }.into_edit()]);
        let outside = timeline.apply(&TimelineAction::SetEditCursor { at: 9.0 }).expect("moves");
        assert!(split_selected(&project(), &outside).is_empty());
    }

    #[test]
    fn zoom_about_the_pointer_stays_in_range() {
        let view = View { zoom: 40.0, ..Timeline::default().view };
        assert_eq!(zoom_around(&view, 2.0, 5.0), TimelineAction::ZoomAround { factor: 2.0, at: 5.0 }.into());
        let far = View { zoom: ZOOM_RANGE.1, ..view };
        assert_eq!(zoom_around(&far, 2.0, 5.0), TimelineAction::ZoomAround { factor: 1.0, at: 5.0 }.into());
    }
}
