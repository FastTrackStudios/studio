//! Every click, drag and key on the arrangement, as the action it asks for.
//!
//! Old Studio's arrangement called the engine (`transport.set_position`,
//! `items.deselect_all` then `handle.select`, `envelope.show_in_lane`,
//! `transport.play_stop`). Here each is a pure function from what the
//! arrangement shows to an [`Edit`], which the view hands to its `execute`.

use automation::{AutomationAction, EnvelopeId};
use item::ItemId;
use timeline::{MAX_ZOOM, MIN_ZOOM, Pick, TimelineAction, View};
use track::TrackId;
use transport::TransportAction;

use crate::Edit;

/// A plain click on the ruler (or the marker and region bands) at `x`
/// pixels into the canvas: the playhead goes there (old `seek_to_seconds`,
/// REAPER's `MM_CTX_RULER_CLK`). Never before the start.
pub fn seek(x: f32, pixels_per_second: f32) -> Edit {
    let seconds = (f64::from(x) / f64::from(pixels_per_second.max(f32::EPSILON))).max(0.0);
    TransportAction::Seek { seconds }.into()
}

/// A plain click on an item: it, and nothing else, selected (old
/// `select_only_item`, REAPER's `MM_CTX_ITEMLOWER_CLK`); a click on an
/// empty lane clears the item selection. With the modifier, the item is
/// toggled in or out of the selection instead.
pub fn select_item(item: Option<ItemId>, add: bool) -> Edit {
    match item {
        Some(item) => TimelineAction::SelectItems {
            items: vec![item],
            how: if add { Pick::Toggle } else { Pick::Only },
        },
        None => TimelineAction::SelectItems {
            items: Vec::new(),
            how: Pick::Only,
        },
    }
    .into()
}

/// An envelope lane dragged to `height` pixels: its new height, never
/// below REAPER's floor (old `show_in_lane(height)`).
pub fn resize_lane(id: EnvelopeId, height: f32) -> Edit {
    let height = height.max(crate::ENVELOPE_LANE_MIN_H).round() as u32;
    crate::Edit::Project(AutomationAction::SetLaneHeight { id, height: Some(height) }.into())
}

/// The fewest and most pixels a second the arrangement's zoom buttons and
/// wheel go to (old arrangement's clamp), inside the contract's.
pub const ZOOM_RANGE: (f64, f64) = (2.0, 4000.0);

/// The zoom (pixels a second) the arrangement starts at, and goes back to.
pub const DEFAULT_ZOOM: f64 = 40.0;

/// Zoom by `factor` (the buttons: 0.8 out, 1.25 in; the wheel: 0.9, 1.1),
/// kept inside [`ZOOM_RANGE`].
pub fn zoom_by(view: &View, factor: f64) -> Edit {
    let zoom = (view.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1).clamp(MIN_ZOOM, MAX_ZOOM);
    TimelineAction::SetZoom { zoom }.into()
}

/// Back to the zoom the arrangement starts at.
pub fn zoom_reset() -> Edit {
    TimelineAction::SetZoom { zoom: DEFAULT_ZOOM }.into()
}

/// Select the next (`step` 1) or previous (−1) track from the one
/// selected first, or the first track when none is (old `40285`/`40286`,
/// j and k). Stops at either end.
pub fn step_track_selection(tracks: &[TrackId], selected: &[TrackId], step: i32) -> Option<Edit> {
    if tracks.is_empty() {
        return None;
    }
    let at = selected.first().and_then(|first| tracks.iter().position(|track| track == first));
    let next = match at {
        Some(at) => (at as i64 + i64::from(step)).clamp(0, tracks.len() as i64 - 1) as usize,
        None => 0,
    };
    Some(
        TimelineAction::SelectTracks {
            tracks: vec![tracks[next]],
            how: Pick::Only,
        }
        .into(),
    )
}

/// What one of a keybind profile's REAPER action ids asks of the
/// transport and the edit cursor: the subset with a standalone equivalent
/// (old `execute_transport_action`). `None` for every other id, and for
/// the ones no contract can do yet (`40073` play/pause and `1013` record:
/// the `transport` contract has neither).
///
/// `playing` and `edit_cursor` are what's shown; `bar` is a bar's length
/// in seconds.
pub fn transport_command(action_id: &str, playing: bool, edit_cursor: f64, bar: f64) -> Option<Edit> {
    Some(match action_id {
        // Play/Stop.
        "40044" if playing => TransportAction::Stop.into(),
        "40044" => TransportAction::Play.into(),
        // Go to the start of the project.
        "40042" | "40161" => TransportAction::Seek { seconds: 0.0 }.into(),
        // The edit cursor to the previous or next bar.
        "40838" => TimelineAction::SetEditCursor {
            at: (edit_cursor - bar).max(0.0),
        }
        .into(),
        "40837" => TimelineAction::SetEditCursor { at: edit_cursor + bar }.into(),
        _ => return None,
    })
}

/// A bar's length in seconds at `bpm` quarter notes a minute and
/// `beats_per_bar` quarter-note beats (old `240 / bpm` for 4/4).
pub fn bar_seconds(bpm: f64, beats_per_bar: u32) -> f64 {
    f64::from(beats_per_bar.max(1)) * 60.0 / bpm.max(1.0)
}

/// Where a pointer is over the arrangement, in the document's units: the
/// time under it and the track whose lane it's in (none over the ruler, an
/// envelope lane, or below the last track). What a person's presence
/// carries, so others draw it on their own screens whatever their zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerAt {
    pub seconds: f64,
    pub track: Option<TrackId>,
    /// How far down its row, 0 at the top to 1 at the foot (what tells an
    /// item's fade handle, in its top corner, from its body). Not presence:
    /// a row's height is this window's.
    pub across: f64,
}

/// The pointer at `x`, `y` pixels into the lanes (the canvas: time 0 at
/// x 0, the first lane's top at y 0, scroll already added), at
/// `pixels_per_second`, over `rows`: each lane's track (none for an
/// envelope lane), top and height, as the arrangement lays them out.
/// Never before the start.
pub fn pointer_at(x: f64, y: f64, pixels_per_second: f64, rows: &[(Option<TrackId>, f32, f32)]) -> PointerAt {
    let seconds = (x / pixels_per_second.max(f64::EPSILON)).max(0.0);
    let row = rows.iter().find(|(_, top, height)| (f64::from(*top)..f64::from(*top + *height)).contains(&y));
    let track = row.and_then(|(track, _, _)| *track);
    let across = row.map_or(0.5, |(_, top, height)| ((y - f64::from(*top)) / f64::from(height.max(1.0))).clamp(0.0, 1.0));
    PointerAt { seconds, track, across }
}

/// A double-click on the track panel's empty space, below the last track:
/// a new track at the end, named by its number ("Track 4"), with the next
/// id after the highest in the project (REAPER's `MM_CTX_TCP_DBLCLK` on
/// empty space: insert a track).
pub fn add_track(project: &project::ProjectState) -> Edit {
    let id = project.tracks.all().iter().map(|track| track.id.0).max().unwrap_or(0) + 1;
    let name = format!("Track {}", project.tracks.all().len() + 1);
    Edit::Project(project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(TrackId(id), name) }))
}

/// A track's name being typed in the track panel (view state, this
/// window's only): which track, and what's typed so far. A double-click on
/// the name starts it empty, so what's typed replaces the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renaming {
    pub track: TrackId,
    pub typed: String,
}

/// What a key does to a name being typed.
#[allow(clippy::large_enum_variant, reason = "one a gesture, handed on at once: a project action is large (704 bytes since rewrite 2b1f4a8ce), boxing it would only move the copy")]
#[derive(Debug, Clone, PartialEq)]
pub enum Typed {
    /// Still typing: the name so far.
    Still(Renaming),
    /// Finished: the rename, if there is one (Enter on a new name), or none
    /// (Escape, or Enter on nothing or the same name).
    Done(Option<Edit>),
}

/// `key` (its name: "a", "Enter", "Backspace", "Escape") pressed while
/// `renaming` a track now called `current`.
pub fn rename_key(renaming: &Renaming, key: &str, current: &str) -> Typed {
    let mut next = renaming.clone();
    match key {
        "Enter" => {
            let name = renaming.typed.trim();
            let edit = (!name.is_empty() && name != current)
                .then(|| Edit::Project(project::ProjectAction::Track(track::TrackAction::RenameTrack { id: renaming.track, name: name.to_owned() })));
            Typed::Done(edit)
        }
        "Escape" => Typed::Done(None),
        "Backspace" => {
            next.typed.pop();
            Typed::Still(next)
        }
        typed if typed.chars().count() == 1 => {
            next.typed.push_str(typed);
            Typed::Still(next)
        }
        // Arrows, Tab and the rest: the name as it is.
        _ => Typed::Still(next),
    }
}

/// A knob on the track panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knob {
    Volume,
    Pan,
}

/// A track panel knob grabbed at `grab_y` with the strip at `grab_value`
/// (its gain, or its pan) and let go at `y`: the one edit the drag asks
/// for, by the mixer's own drag rule (up raises; `fine` for small steps).
pub fn knob_release(knob: Knob, strip: mixer::StripId, grab_value: f64, grab_y: f32, y: f32, fine: bool) -> Edit {
    use mixer_view_model::gesture::{Feel, drag_pan, drag_volume};
    let edit = match knob {
        Knob::Volume => drag_volume(strip, grab_value, grab_y, y, fine, Feel::DEFAULT),
        Knob::Pan => drag_pan(strip, grab_value, grab_y, y, fine, Feel::DEFAULT),
    };
    edit.into()
}

/// How far, in pixels, a press on the ruler must move before it selects
/// time instead of being a click (which seeks).
pub const RULER_DRAG_PX: f32 = 3.0;

/// A drag across the ruler from `from_x` to `to_x` pixels into the canvas:
/// the time between selected (REAPER's `MM_CTX_RULER` default). None when
/// it moved less than [`RULER_DRAG_PX`]: a click.
pub fn ruler_drag(from_x: f32, to_x: f32, pixels_per_second: f32) -> Option<Edit> {
    if (to_x - from_x).abs() < RULER_DRAG_PX || pixels_per_second <= 0.0 {
        return None;
    }
    let (a, b) = (from_x.min(to_x).max(0.0), from_x.max(to_x).max(0.0));
    let range = timeline::Range { start: f64::from(a / pixels_per_second), end: f64::from(b / pixels_per_second) };
    Some(TimelineAction::SetTimeSelection { range: Some(range) }.into())
}

/// The arrangement's surface scrolled to `left`, `top` pixels (the wheel,
/// a scrollbar): the view's scroll follows, when it moved by half a pixel
/// or more (the time scrolled to, and how far down the tracks are).
pub fn scrolled(view: &View, left: f64, top: f64) -> Vec<Edit> {
    let mut edits = Vec::new();
    let at = (left / view.zoom.max(f64::EPSILON)).max(0.0);
    if (at - view.scroll).abs() * view.zoom >= 0.5 {
        edits.push(TimelineAction::ScrollTo { at }.into());
    }
    if (top - view.top).abs() >= 0.5 {
        edits.push(TimelineAction::ScrollTracks { top: top.max(0.0) }.into());
    }
    edits
}

/// Pixels one notch of the wheel scrolls.
pub const WHEEL_NOTCH_PX: f64 = 48.0;

/// How far a turn of the wheel goes, in the unit it came in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelBy {
    /// A mouse's notches (lines).
    Notches(f64),
    /// A trackpad's pixels.
    Pixels(f64),
    /// Pages: a view's height each.
    Pages(f64),
}

/// The wheel turned `by`: the tracks scroll down (or, with `shift`, the
/// time scrolls on), never before the top or the start. A page is
/// `page_px` pixels.
pub fn wheel(view: &View, by: WheelBy, page_px: f64, shift: bool) -> Edit {
    let px = match by {
        WheelBy::Notches(notches) => notches * WHEEL_NOTCH_PX,
        WheelBy::Pixels(px) => px,
        WheelBy::Pages(pages) => pages * page_px,
    };
    if shift {
        let at = (view.scroll + px / view.zoom.max(f64::EPSILON)).max(0.0);
        TimelineAction::ScrollTo { at }.into()
    } else {
        TimelineAction::ScrollTracks { top: (view.top + px).max(0.0) }.into()
    }
}

/// A track grabbed by its number in the track panel and let go over
/// `onto`: it takes `onto`'s place (and folder), the others moving to make
/// room. None when let go over itself or over no track.
pub fn reorder(project: &project::ProjectState, dragged: TrackId, onto: Option<TrackId>) -> Option<Edit> {
    let onto = onto.filter(|onto| *onto != dragged)?;
    let tracks = project.tracks.all();
    let to = tracks.iter().position(|track| track.id == onto)?;
    let parent = tracks[to].parent.filter(|parent| *parent != dragged);
    Some(Edit::Project(project::ProjectAction::Track(track::TrackAction::MoveTrack { id: dragged, to: to as u32, parent })))
}

/// A click on a track's panel: that track selected, and nothing else (or,
/// `add`, as well as the others).
pub fn select_track(track: TrackId, add: bool) -> Edit {
    TimelineAction::SelectTracks { tracks: vec![track], how: if add { Pick::Add } else { Pick::Only } }.into()
}

/// A media file (`media/Bass loop.wav`, `seconds` long) dragged from the
/// media browser and let go `at` a track's lane: an audio item of it there,
/// with the next item id. None over no track.
pub fn media_drop(project: &project::ProjectState, file: &str, seconds: f64, at: PointerAt) -> Option<Edit> {
    let track = at.track?;
    let id = ItemId(project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1);
    let item = audio_item::AudioItem::new(file).item(id, track, at.seconds.max(0.0), seconds.max(0.01));
    Some(Edit::Project(project::ProjectAction::Item(item::ItemAction::AddItem { item })))
}
