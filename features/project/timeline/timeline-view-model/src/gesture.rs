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
/// pixels into the canvas: the edit cursor and playhead go there (old `seek_to_seconds`,
/// REAPER's `MM_CTX_RULER_CLK`). Never before the start.
pub fn seek(x: f64, pixels_per_second: f64) -> Vec<Edit> {
    let seconds = (x / pixels_per_second.max(f64::EPSILON)).max(0.0);
    vec![
        TimelineAction::SetEditCursor { at: seconds }.into(),
        TransportAction::Seek { seconds }.into(),
    ]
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
    let row = rows
        .iter()
        .find(|(_, top, height)| (f64::from(*top)..f64::from(*top + *height)).contains(&y));
    let track = row.and_then(|(track, _, _)| *track);
    let across = row.map_or(0.5, |(_, top, height)| {
        ((y - f64::from(*top)) / f64::from(height.max(1.0))).clamp(0.0, 1.0)
    });
    PointerAt { seconds, track, across }
}

/// A new track, said to be one where it's made. An edit that only adds a
/// track (a plain one duplicated) isn't.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTrack {
    pub id: TrackId,
    /// Added, and put in its place: one step.
    pub edit: Edit,
}

/// A double-click on the track panel's empty space, below the last track:
/// a new track at the end, named by its number ("Track 4", or the next no
/// track has), with the next id no track or kept mix has (REAPER's
/// `MM_CTX_TCP_DBLCLK` on empty space: insert a track).
pub fn add_track(project: &project::ProjectState) -> NewTrack {
    let track = next_track(project);
    NewTrack {
        id: track.id,
        edit: Edit::Project(track::TrackAction::AddTrack { track }.into()),
    }
}

/// A new track right under the lowest of the `selected` ones, in the same
/// folder (REAPER's "Insert new track"); inside it, first, if it's a folder.
/// A folder that's `folded` stays shut: the new track goes after all that's
/// in it, in sight. At the end with nothing selected.
#[must_use]
pub fn add_track_under(project: &project::ProjectState, folded: &[TrackId], selected: &[TrackId]) -> NewTrack {
    let tracks = &project.tracks;
    let Some(at) = selected.iter().filter_map(|id| tracks.index_of(*id)).max() else {
        return add_track(project);
    };
    let under = &tracks.all()[at];
    let holds = |folder: TrackId| tracks.all().iter().any(|track| track.parent == Some(folder));
    let shut = tracks
        .all()
        .iter()
        .find(|folder| folded.contains(&folder.id) && holds(folder.id) && tracks.is_within(under.id, folder.id));
    let (to, parent) = if let Some(folder) = shut {
        let last = tracks.all().iter().rposition(|track| tracks.is_within(track.id, folder.id));
        (last.unwrap_or(at) + 1, folder.parent)
    } else if holds(under.id) {
        (at + 1, Some(under.id))
    } else {
        (at + 1, under.parent)
    };
    let mut track = next_track(project);
    track.parent = parent;
    let id = track.id;
    let add = project::ProjectAction::Track(track::TrackAction::AddTrack { track });
    let edit = if to == tracks.all().len() {
        Edit::Project(add)
    } else {
        let place = track::TrackAction::MoveTrack { id, to: to as u32, parent };
        Edit::Together(vec![add, place.into()])
    };
    NewTrack { id, edit }
}

/// The next track of a song: the next id, and the first number no track is
/// named by.
fn next_track(project: &project::ProjectState) -> track::Track {
    let tracks = project.tracks.all();
    let name = (tracks.len() + 1..)
        .map(|number| format!("Track {number}"))
        .find(|name| tracks.iter().all(|track| track.name != *name))
        .expect("some number is free");
    track::Track::new(project.next_track(), name)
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
#[allow(
    clippy::large_enum_variant,
    reason = "one a gesture, handed on at once: a project action is large (704 bytes since rewrite 2b1f4a8ce), boxing it would only move the copy"
)]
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
            let edit = (!name.is_empty() && name != current).then(|| {
                Edit::Project(project::ProjectAction::Track(track::TrackAction::RenameTrack {
                    id: renaming.track,
                    name: name.to_owned(),
                }))
            });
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

/// `edit` with the group of the track it moves, as the mixer's own
/// gestures have it ([`mixer_view_model::gang`]): a fader, a pan or a
/// button on a track that leads others moves them too, unless it's meant
/// for that track `alone`. Any other edit as it is.
#[must_use]
pub fn with_its_group(project: &project::ProjectState, edit: Edit, alone: bool) -> Edit {
    match edit {
        Edit::Project(project::ProjectAction::Mixer(action)) => Edit::Project(mixer_view_model::gang::action(project, action, alone)),
        other => other,
    }
}

/// How far, in pixels, a press on the ruler must move before it selects
/// time instead of being a click (which seeks).
pub const RULER_DRAG_PX: f32 = 3.0;

/// The stretch a drag across the ruler from `from_x` to `to_x` pixels into
/// the canvas marks, seconds. With a `grid` (seconds): the press snaps to
/// its nearest line, which stays the pivot whichever way the drag goes,
/// and the other end snaps away from it (right: up to the line past the
/// pointer; left: down to the line before it), never less than a step. So
/// a drag from bar 4 marks bars 4 to 6 going right and bars 2 to 4 going
/// left, never part of bar 4 the other way. Never before the start. None
/// when it moved less than [`RULER_DRAG_PX`] (a click) or would be shorter
/// than the transport's 10 ms.
pub fn ruler_range(from_x: f64, to_x: f64, pixels_per_second: f64, grid: Option<f64>) -> Option<timeline::Range> {
    if (to_x - from_x).abs() < f64::from(RULER_DRAG_PX) || pixels_per_second <= 0.0 {
        return None;
    }
    let (from, to) = ((from_x / pixels_per_second).max(0.0), (to_x / pixels_per_second).max(0.0));
    let (start, end) = match grid.filter(|step| *step > 0.0) {
        Some(step) => {
            let pivot = (from / step).round() * step;
            if to >= from {
                (pivot, ((to / step).ceil() * step).max(pivot + step))
            } else {
                (((to / step).floor() * step).min(pivot - step).max(0.0), pivot)
            }
        }
        None => (from.min(to), from.max(to)),
    };
    (end - start >= 0.01).then_some(timeline::Range { start, end })
}

/// A drag across the ruler (Logic's bar ruler): the stretch it marks
/// ([`ruler_range`]) becomes the loop range and the time selection with
/// it. Never a seek: the playhead stays where it is. Nothing for a click.
pub fn loop_drag(from_x: f64, to_x: f64, pixels_per_second: f64, grid: Option<f64>) -> Vec<Edit> {
    ruler_range(from_x, to_x, pixels_per_second, grid).map_or_else(Vec::new, looped)
}

/// `range` looped, and the time selection with it: a stretch dragged across
/// the ruler (Logic's cycle area), a section picked from its menu.
#[must_use]
pub fn looped(range: timeline::Range) -> Vec<Edit> {
    vec![
        TimelineAction::SetTimeSelection { range: Some(range) }.into(),
        TransportAction::SetLoopRange {
            start: range.start,
            end: range.end,
        }
        .into(),
        TransportAction::SetLooping { on: true }.into(),
    ]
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
        TimelineAction::ScrollTracks {
            top: (view.top + px).max(0.0),
        }
        .into()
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
    Some(Edit::Project(project::ProjectAction::Track(track::TrackAction::MoveTrack {
        id: dragged,
        to: to as u32,
        parent,
    })))
}

/// A click on a track's panel: that track selected, and nothing else (or,
/// `add`, as well as the others).
pub fn select_track(track: TrackId, add: bool) -> Edit {
    TimelineAction::SelectTracks {
        tracks: vec![track],
        how: if add { Pick::Add } else { Pick::Only },
    }
    .into()
}

/// How a press on a track's panel picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackPress {
    /// That track, nothing else.
    Only,
    /// That track in if it was out, out if it was in (Cmd).
    Toggle,
    /// Every track from the anchor to it added (Shift).
    Range,
}

/// A press on `track`'s panel, picking `how`, from `anchor` (the track
/// pressed last without Shift), over the tracks as the panel lists them
/// (`shown`): the selection it makes, and the anchor after it. A plain
/// press and a Cmd press both move the anchor to `track`, so a range picked
/// after a Cmd press starts there, the tracks picked before staying picked.
/// A range with no anchor, or one no longer listed, is a plain press.
pub fn press_track(track: TrackId, how: TrackPress, anchor: Option<TrackId>, shown: &[TrackId]) -> (Edit, TrackId) {
    let at = |one: TrackId| shown.iter().position(|listed| *listed == one);
    match (how, anchor.and_then(|anchor| Some((anchor, at(anchor)?, at(track)?)))) {
        (TrackPress::Range, Some((anchor, from, to))) => {
            let range = shown[from.min(to)..=from.max(to)].to_vec();
            (
                TimelineAction::SelectTracks {
                    tracks: range,
                    how: Pick::Add,
                }
                .into(),
                anchor,
            )
        }
        (TrackPress::Toggle, _) => (
            TimelineAction::SelectTracks {
                tracks: vec![track],
                how: Pick::Toggle,
            }
            .into(),
            track,
        ),
        (TrackPress::Only | TrackPress::Range, _) => (select_track(track, false), track),
    }
}

/// `tracks` deleted, as one step: those inside them too, every item on
/// them first, then each track with nothing left inside it (a folder after
/// what's in it). A track that went out through one of them is on its
/// folder or the master again, not silent. Nothing for no tracks.
pub fn remove_tracks(project: &project::ProjectState, tracks: &[TrackId]) -> Vec<project::ProjectAction> {
    let all = project.tracks.all();
    let going: Vec<TrackId> = all
        .iter()
        .map(|track| track.id)
        .filter(|id| tracks.iter().any(|picked| picked == id || project.tracks.is_within(*id, *picked)))
        .collect();
    remove_exact(project, going)
}

/// Delete only the selected rows and their own clips. Lift every remaining
/// child past all deleted ancestors, preserving order and intact subfolders.
pub fn keep_children(project: &project::ProjectState, selected: &[TrackId]) -> Option<Vec<project::ProjectAction>> {
    let all = project.tracks.all();
    let mut actions = Vec::new();
    for (index, t) in all.iter().enumerate().filter(|(_, t)| !selected.contains(&t.id)) {
        let mut parent = t.parent;
        while let Some(id) = parent.filter(|id| selected.contains(id)) {
            parent = project.tracks.get(id)?.parent;
        }
        if parent != t.parent {
            actions.push(
                track::TrackAction::MoveTrack {
                    id: t.id,
                    to: index as u32,
                    parent,
                }
                .into(),
            );
        }
    }
    if actions.is_empty() {
        return None;
    }
    actions.extend(remove_exact(project, selected.to_vec()));
    Some(actions)
}

fn remove_exact(project: &project::ProjectState, going: Vec<TrackId>) -> Vec<project::ProjectAction> {
    let all = project.tracks.all();
    let mut actions: Vec<project::ProjectAction> = project
        .items
        .all()
        .iter()
        .filter(|item| going.contains(&item.track))
        .map(|item| item::ItemAction::RemoveItem { id: item.id }.into())
        .collect();
    actions.extend(mixer_view_model::output::buses_gone(project, &going));
    // A gate they opened would never open again.
    actions.extend(mixer_view_model::sources_gone(project, &going));
    let mut left = going;
    while !left.is_empty() {
        let (leaves, folders): (Vec<TrackId>, Vec<TrackId>) = left
            .iter()
            .partition(|id| !all.iter().any(|track| track.parent == Some(**id) && left.contains(&track.id)));
        // Folders are a tree (`Tracks` keeps them one), so each round has a leaf.
        assert!(!leaves.is_empty(), "folders form a tree");
        actions.extend(
            leaves
                .into_iter()
                .map(|id| project::ProjectAction::from(track::TrackAction::RemoveTrack { id })),
        );
        left = folders;
    }
    actions
}

/// Play from `seconds`: the transport alone, the edit cursor left where it is.
pub fn play_from(seconds: f64) -> Edit {
    TransportAction::Seek { seconds }.into()
}

/// The number the next item gets.
pub(crate) fn next_item(project: &project::ProjectState) -> ItemId {
    ItemId(project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1)
}

/// A media file (`media/Bass loop.wav`, `seconds` long) dragged from the
/// media browser and let go `at` a track's lane: an audio item of it there,
/// with the next item id; under the last track, on a new track named for it.
pub fn media_drop(project: &project::ProjectState, file: &str, seconds: f64, at: PointerAt) -> Edit {
    let track = at.track.unwrap_or_else(|| project.next_track());
    let item = audio_item::AudioItem::new(file).item(next_item(project), track, at.seconds.max(0.0), seconds.max(0.01));
    let add = project::ProjectAction::Item(item::ItemAction::AddItem { item });
    if at.track.is_some() {
        return Edit::Project(add);
    }
    let name = std::path::Path::new(file)
        .file_stem()
        .map_or_else(|| "Media".into(), |stem| stem.to_string_lossy());
    let made = track::TrackAction::AddTrack {
        track: track::Track::new(track, &*name),
    };
    Edit::Together(vec![made.into(), add])
}

/// Where tracks dragged in the track panel would land: after `after`'s
/// row (none: before the first), inside `parent` (none: at the top).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackDrop {
    pub after: Option<TrackId>,
    pub parent: Option<TrackId>,
}

/// How deep `id` is in folders (0: at the top).
fn depth_of(tracks: &[track::Track], id: TrackId) -> u32 {
    let mut depth = 0;
    let mut at = tracks.iter().find(|track| track.id == id).and_then(|track| track.parent);
    while let Some(parent) = at {
        depth += 1;
        at = tracks.iter().find(|track| track.id == parent).and_then(|track| track.parent);
    }
    depth
}

/// Whether `id` is `folder` or inside it, however deep.
fn within(tracks: &[track::Track], id: TrackId, folder: TrackId) -> bool {
    let mut at = Some(id);
    while let Some(here) = at {
        if here == folder {
            return true;
        }
        at = tracks.iter().find(|track| track.id == here).and_then(|track| track.parent);
    }
    false
}

/// The tracks a drag of `grabbed` takes: the selected ones when it's among
/// them, else it alone; each in project order, none inside another taken
/// (a folder takes what's in it).
#[must_use]
pub fn tracks_dragged(project: &project::ProjectState, grabbed: TrackId, selected: &[TrackId]) -> Vec<TrackId> {
    let tracks = project.tracks.all();
    let taken: Vec<TrackId> = if selected.contains(&grabbed) {
        selected.to_vec()
    } else {
        vec![grabbed]
    };
    tracks
        .iter()
        .map(|track| track.id)
        .filter(|id| taken.contains(id) && !taken.iter().any(|other| other != id && within(tracks, *id, *other)))
        .collect()
}

/// Where `moving` would land with the pointer at `y` (the lanes' rows'
/// coordinates) and `across` the track panel (0 its left edge, 1 its
/// right, REAPER's rule): between the two rows `y` is nearest the gap of,
/// as deep in folders as `across` says, from the row below's depth (it
/// stays in its folder) at the left to inside the row above (a folder
/// made of it) at the right. `rows` are the rows shown, top first: each
/// track, its top and height.
#[must_use]
pub fn track_drop(
    project: &project::ProjectState,
    moving: &[TrackId],
    rows: &[(TrackId, f64, f64)],
    y: f64,
    across: f64,
) -> Option<TrackDrop> {
    let tracks = project.tracks.all();
    let shown: Vec<&(TrackId, f64, f64)> = rows
        .iter()
        .filter(|(track, _, _)| !moving.iter().any(|moved| within(tracks, *track, *moved)))
        .collect();
    let gap = shown.iter().filter(|(_, top, height)| top + height / 2.0 <= y).count();
    let above = gap.checked_sub(1).map(|at| shown[at].0);
    let below = shown.get(gap).map(|row| row.0);
    let deepest = above.map_or(0, |above| depth_of(tracks, above) + 1);
    let least = below.map_or(0, |below| depth_of(tracks, below)).min(deepest);
    let levels = deepest - least + 1;
    let depth = (least + (across.clamp(0.0, 1.0) * f64::from(levels)).floor() as u32).min(deepest);
    // Its folder: the row above's, or its folder's folder, at that depth.
    let mut parent = above;
    if let Some(above) = above {
        for _ in depth..=depth_of(tracks, above) {
            parent = parent
                .and_then(|at| tracks.iter().find(|track| track.id == at))
                .and_then(|track| track.parent);
        }
    }
    Some(TrackDrop {
        after: above,
        parent: if depth == 0 { None } else { parent },
    })
}

/// The moves that put `moving` (and what's in them) where `drop` says, in
/// their order: one step. None when they're there already.
#[must_use]
pub fn move_tracks(project: &project::ProjectState, moving: &[TrackId], drop: TrackDrop) -> Vec<track::TrackAction> {
    let tracks = project.tracks.all();
    let moved = |id: TrackId| moving.iter().any(|root| within(tracks, id, *root));
    let rest: Vec<TrackId> = tracks.iter().map(|track| track.id).filter(|id| !moved(*id)).collect();
    let taken: Vec<TrackId> = tracks.iter().map(|track| track.id).filter(|id| moved(*id)).collect();
    // Where they go among the rest: straight after the row above when it's
    // their folder (its first tracks), else after all that's in it.
    let at = match drop.after {
        None => 0,
        Some(after) if drop.parent == Some(after) => rest.iter().position(|id| *id == after).map_or(0, |at| at + 1),
        Some(after) => rest.iter().rposition(|id| within(tracks, *id, after)).map_or(0, |at| at + 1),
    };
    let mut order = rest;
    order.splice(at..at, taken.iter().copied());
    let parent_of = |id: TrackId| {
        if moving.contains(&id) {
            drop.parent
        } else {
            tracks.iter().find(|track| track.id == id).and_then(|track| track.parent)
        }
    };
    let unmoved = order
        .iter()
        .zip(tracks)
        .all(|(id, track)| *id == track.id && parent_of(*id) == track.parent);
    if unmoved {
        return Vec::new();
    }
    // Top first, whichever track belongs at each place put there (from
    // further down: those above it are already where they belong), its
    // folder set: the order and the folders as they'll be.
    let mut now: Vec<TrackId> = tracks.iter().map(|track| track.id).collect();
    let mut moves = Vec::new();
    for (to, id) in order.iter().enumerate() {
        let here = tracks.iter().find(|track| track.id == *id).and_then(|track| track.parent);
        if now[to] == *id && here == parent_of(*id) {
            continue;
        }
        let from = now.iter().position(|each| each == id).unwrap_or(to);
        now.remove(from);
        now.insert(to, *id);
        moves.push(track::TrackAction::MoveTrack {
            id: *id,
            to: to as u32,
            parent: parent_of(*id),
        });
    }
    moves
}

#[cfg(test)]
mod track_drops {
    use super::*;
    use track::Track;

    const DRUMS: TrackId = TrackId(1);
    const KICK: TrackId = TrackId(2);
    const SNARE: TrackId = TrackId(3);
    const BASS: TrackId = TrackId(4);
    const KEYS: TrackId = TrackId(5);

    /// Drums (Kick, Snare), Bass, Keys; rows of 60 pixels.
    fn song() -> (project::ProjectState, Vec<(TrackId, f64, f64)>) {
        let inside = |id, name, parent| Track {
            parent: Some(parent),
            ..Track::new(id, name)
        };
        let project = project::ProjectState::from_parts(
            [
                Track::new(DRUMS, "Drums"),
                inside(KICK, "Kick", DRUMS),
                inside(SNARE, "Snare", DRUMS),
                Track::new(BASS, "Bass"),
                Track::new(KEYS, "Keys"),
            ],
            [],
        );
        let rows = [DRUMS, KICK, SNARE, BASS, KEYS]
            .iter()
            .enumerate()
            .map(|(n, id)| (*id, n as f64 * 60.0, 60.0))
            .collect();
        (project, rows)
    }

    /// The tracks after `moves`, top first, each with its folder.
    fn after(project: &project::ProjectState, moves: Vec<track::TrackAction>) -> Vec<(TrackId, Option<TrackId>)> {
        let actions: Vec<project::ProjectAction> = moves.into_iter().map(project::ProjectAction::Track).collect();
        let moved = project.apply_all(&actions).expect("the moves are allowed");
        moved.tracks.all().iter().map(|track| (track.id, track.parent)).collect()
    }

    #[test]
    fn across_the_panel_picks_how_deep_it_lands() {
        let (project, rows) = song();
        // Between Snare and Bass: at the left, the top; in the middle, in
        // Drums after Snare; at the right, inside Snare (a folder made of it).
        let at = |across| track_drop(&project, &[KEYS], &rows, 175.0, across).expect("a place");
        assert_eq!(
            at(0.0),
            TrackDrop {
                after: Some(SNARE),
                parent: None
            }
        );
        assert_eq!(
            at(0.5),
            TrackDrop {
                after: Some(SNARE),
                parent: Some(DRUMS)
            }
        );
        assert_eq!(
            at(1.0),
            TrackDrop {
                after: Some(SNARE),
                parent: Some(SNARE)
            }
        );
        assert_eq!(
            after(&project, move_tracks(&project, &[KEYS], at(0.5))),
            [
                (DRUMS, None),
                (KICK, Some(DRUMS)),
                (SNARE, Some(DRUMS)),
                (KEYS, Some(DRUMS)),
                (BASS, None)
            ],
            "into Drums, after Snare"
        );
        assert_eq!(
            after(&project, move_tracks(&project, &[KEYS], at(0.0))),
            [(DRUMS, None), (KICK, Some(DRUMS)), (SNARE, Some(DRUMS)), (KEYS, None), (BASS, None)],
            "at the top, after Drums"
        );
    }

    #[test]
    fn right_under_a_folder_it_goes_in_whatever_across() {
        let (project, rows) = song();
        for across in [0.0, 1.0] {
            let drop = track_drop(&project, &[KEYS], &rows, 55.0, across).expect("a place");
            assert_eq!(
                drop,
                TrackDrop {
                    after: Some(DRUMS),
                    parent: Some(DRUMS)
                },
                "Kick below keeps it in Drums"
            );
            assert_eq!(
                after(&project, move_tracks(&project, &[KEYS], drop))[1],
                (KEYS, Some(DRUMS)),
                "Drums' first"
            );
        }
    }

    #[test]
    fn a_folder_takes_what_is_in_it_and_the_selection_goes_together() {
        let (project, rows) = song();
        let moving = tracks_dragged(&project, DRUMS, &[DRUMS, KICK]);
        assert_eq!(moving, [DRUMS], "Kick is Drums'");
        let drop = track_drop(&project, &moving, &rows, 290.0, 0.0).expect("under Keys");
        assert_eq!(
            drop,
            TrackDrop {
                after: Some(KEYS),
                parent: None
            }
        );
        assert_eq!(
            after(&project, move_tracks(&project, &moving, drop)),
            [(BASS, None), (KEYS, None), (DRUMS, None), (KICK, Some(DRUMS)), (SNARE, Some(DRUMS))]
        );
        // Bass and Keys selected and dragged up by Keys: both, in order, first.
        let both = tracks_dragged(&project, KEYS, &[KEYS, BASS]);
        assert_eq!(both, [BASS, KEYS]);
        let drop = track_drop(&project, &both, &rows, 10.0, 0.0).expect("at the top");
        assert_eq!(
            after(&project, move_tracks(&project, &both, drop))[..2],
            [(BASS, None), (KEYS, None)]
        );
        // Let go where it was: nothing.
        let still = track_drop(&project, &[BASS], &rows, 175.0, 0.0).expect("where it is");
        assert!(move_tracks(&project, &[BASS], still).is_empty());
    }
}

#[cfg(test)]
mod ruler_loop {
    use super::*;

    #[test]
    fn a_drag_pivots_on_the_line_it_was_pressed_at_and_snaps_out_the_way_it_goes() {
        // 100 px a second, a beat of half a second (120 bpm).
        let range = |from, to, grid| ruler_range(from, to, 100.0, grid).map(|range| (range.start, range.end));
        assert_eq!(
            range(120.0, 260.0, Some(0.5)),
            Some((1.0, 3.0)),
            "pressed by 1 s, to 2.6 s: 1 s out to 3 s"
        );
        assert_eq!(
            range(260.0, 120.0, Some(0.5)),
            Some((1.0, 2.5)),
            "pressed by 2.5 s, back to 1.2 s: 1 s to 2.5 s"
        );
        // Bars of 2 s (zoomed out): pressed at bar 4 (6 s), either way bar 4 is the pivot.
        assert_eq!(range(610.0, 950.0, Some(2.0)), Some((6.0, 10.0)), "right: bars 4 to 6");
        assert_eq!(
            range(610.0, 380.0, Some(2.0)),
            Some((2.0, 6.0)),
            "left: bars 2 to 4, none of bar 4 after it"
        );
        assert_eq!(
            range(610.0, 590.0, Some(2.0)),
            Some((4.0, 6.0)),
            "a little left: the bar before the pivot"
        );
        assert_eq!(
            range(110.0, 120.0, Some(0.5)),
            Some((1.0, 1.5)),
            "within a beat: a step from the pivot"
        );
        assert_eq!(range(120.0, 260.0, None), Some((1.2, 2.6)), "snap off: where it was dragged");
        assert_eq!(range(100.0, 101.0, Some(0.5)), None, "a click");
        assert_eq!(range(-50.0, 30.0, None), Some((0.0, 0.3)), "never before the start");
    }

    #[test]
    fn ruler_seek_sets_both_cursors_without_changing_the_selection_or_loop() {
        assert_eq!(
            seek(350., 100.),
            vec![
                TimelineAction::SetEditCursor { at: 3.5 }.into(),
                TransportAction::Seek { seconds: 3.5 }.into(),
            ]
        );
    }

    #[test]
    fn a_ruler_drag_sets_the_loop_range_and_the_selection_loops_it_and_never_seeks() {
        let edits = loop_drag(100.0, 400.0, 100.0, None);
        let range = timeline::Range { start: 1.0, end: 4.0 };
        assert_eq!(
            edits,
            vec![
                Edit::from(TimelineAction::SetTimeSelection { range: Some(range) }),
                Edit::from(TransportAction::SetLoopRange { start: 1.0, end: 4.0 }),
                Edit::from(TransportAction::SetLooping { on: true })
            ]
        );
        assert!(
            !edits
                .iter()
                .any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { .. })))
        );
        assert!(loop_drag(100.0, 101.0, 100.0, None).is_empty(), "a click is a seek, elsewhere");
    }
}
