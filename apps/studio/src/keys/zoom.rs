//! The zoom keys' frames (`z z`, `z v`, `z x`…): what each fits in the
//! arrangement's lanes, as the timeline's own view actions. Old Studio's
//! arrangement worked a key's zoom out in two halves (`views/arrangement/
//! view/src/widget.rs:3328` `zoom_request`, what to frame; `crates/
//! studio-core/proto/daw-view/src/zoom.rs:173` `frame`, the zoom and
//! scroll that fit it); here both are one pure function of the project,
//! this person's timeline and the lanes as the arrangement last published
//! them, with the views zoomed to kept for `z u`, `z r` and the toggles.

use key_bindings::Zoom;
use timeline::{MAX_ROWS, MAX_ZOOM, MIN_ROWS, MIN_ZOOM, Timeline, TimelineAction, View};
use timeline_editing::zoom::ZoomHistory;
use timeline_view_model::gesture::ZOOM_RANGE;
use track::TrackId;

/// The arrangement's header above its ruler, pixels: the geometry's
/// visible height counts it (`timeline-view`'s `HEADER_H`).
const HEADER_H: f64 = 30.0;

/// Where the arrangement's view is: the zoom across (pixels a second),
/// the time at the left edge, how far down the tracks are scrolled
/// (pixels), and the rows' zoom.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Framed {
    pub zoom: f64,
    pub scroll: f64,
    pub top: f64,
    pub rows: f64,
}

impl Framed {
    #[must_use]
    pub fn of(view: &View) -> Framed {
        Framed {
            zoom: view.zoom,
            scroll: view.scroll,
            top: view.top,
            rows: view.rows,
        }
    }

    /// The same view, near enough, for a toggle's "am I showing it" (old
    /// Studio's `Target::near`).
    #[must_use]
    pub fn near(&self, other: &Framed) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-6_f64.max(a.abs().max(b.abs()) * 1e-3);
        close(self.zoom, other.zoom)
            && close(self.rows, other.rows)
            && (self.scroll - other.scroll).abs() * self.zoom < 1.0
            && (self.top - other.top).abs() < 1.0
    }

    /// The actions that put the view here from `now`, the rows' zoom before
    /// the scroll down it's scrolled at; none for what's already so.
    #[must_use]
    pub fn actions(&self, now: &Framed) -> Vec<TimelineAction> {
        let mut out = Vec::new();
        if self.zoom != now.zoom {
            out.push(TimelineAction::SetZoom { zoom: self.zoom });
        }
        if self.scroll != now.scroll {
            out.push(TimelineAction::ScrollTo { at: self.scroll });
        }
        if self.rows != now.rows {
            out.push(TimelineAction::SetRows { rows: self.rows });
        }
        if self.top != now.top {
            out.push(TimelineAction::ScrollTracks { top: self.top });
        }
        out
    }
}

/// The views zoomed to, walked back and forward.
pub type History = ZoomHistory<Framed>;

/// The lanes as the arrangement draws them: their size on screen, pixels,
/// and each lane's track (none for an envelope lane), top and height at
/// the rows' zoom of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Lanes {
    pub width: f64,
    pub height: f64,
    pub rows: Vec<(Option<TrackId>, f64, f64)>,
}

impl Lanes {
    /// The lanes in what the arrangement published, drawn at the rows'
    /// zoom `rows`; `None` when it published no lanes' box.
    #[must_use]
    pub fn of(geometry: &tool::Geometry, rows: f64) -> Option<Lanes> {
        let ruler = geometry.get("ruler")?;
        let height = geometry.visible.h - HEADER_H + ruler.rect.y;
        let width = geometry.visible.w;
        let rows = rows.max(f64::EPSILON);
        let lanes = geometry
            .anchors
            .iter()
            .filter_map(|anchor| match anchor.kind.as_str() {
                "lane" => Some((
                    Some(TrackId(anchor.num("track") as u64)),
                    anchor.rect.y / rows,
                    anchor.rect.h / rows,
                )),
                "envelope-lane" => Some((None, anchor.rect.y / rows, anchor.rect.h / rows)),
                _ => None,
            })
            .collect();
        (width > 0.0 && height > 0.0).then_some(Lanes {
            width,
            height,
            rows: lanes,
        })
    }

    /// From the top of the first of `tracks`' lanes to the bottom of the
    /// last, at the rows' zoom of one (every lane when `tracks` is none).
    pub(crate) fn span(&self, tracks: Option<&[TrackId]>) -> Option<(f64, f64)> {
        let kept = self
            .rows
            .iter()
            .filter(|(track, _, _)| tracks.is_none_or(|tracks| track.is_some_and(|track| tracks.contains(&track))));
        span(kept.map(|(_, top, height)| (*top, top + height)))
    }
}

/// The view a frame key asks for from `timeline`'s now, in `lanes`; the
/// view actions that get there (none when it's there, or `z u` has
/// nowhere to go). `Err` says why there's nothing to frame.
pub fn frame(
    zoom: Zoom,
    project: &project::ProjectState,
    timeline: &Timeline,
    lanes: &Lanes,
    history: &mut History,
) -> Result<Vec<TimelineAction>, String> {
    let now = Framed::of(&timeline.view);
    let presence = &timeline.presence;
    let song = (0.0, song_end(project));
    let time_selection = presence
        .time_selection
        .filter(|range| range.end > range.start)
        .map(|range| (range.start, range.end));
    let selected: Vec<&item::Item> = presence.items.iter().filter_map(|id| project.items.get(*id)).collect();
    let items_time = span(selected.iter().map(|item| (item.position, item.end())));
    let items_tracks: Vec<TrackId> = selected.iter().map(|item| item.track).collect();
    let (time, rows, toggle) = match zoom {
        Zoom::Back => return Ok(history.back(now).map(|to| to.actions(&now)).unwrap_or_default()),
        Zoom::Forward => return Ok(history.forward(now).map(|to| to.actions(&now)).unwrap_or_default()),
        Zoom::All => (Some(song), lanes.span(None), true),
        Zoom::Song => (Some(song), None, false),
        Zoom::FitTracks => (None, lanes.span(None), false),
        Zoom::ToggleHorizontal => (Some(time_selection.or(items_time).unwrap_or(song)), None, true),
        Zoom::ToggleTracks => (time_selection, lanes.span(Some(&presence.tracks)), true),
        Zoom::Selection => (time_selection.or(items_time), None, false),
        Zoom::Items => (items_time, lanes.span(Some(&items_tracks)), false),
    };
    if time.is_none() && rows.is_none() {
        return Err(match zoom {
            Zoom::ToggleTracks => "select a track to zoom to".to_owned(),
            Zoom::Items => "select an item to zoom to".to_owned(),
            _ => "nothing selected to zoom to".to_owned(),
        });
    }
    let to = history
        .frame(now, toggle, |framed| framed.near(&now), || fit(now, lanes, time, rows))
        .unwrap_or(now);
    Ok(to.actions(&now))
}

/// The view that fills `lanes` with `time` across (seconds) and `rows`
/// down (pixels at the rows' zoom of one), from `now` for an axis left
/// as it is; a span too small to fill them stops at the zoom's limit,
/// starting where the span starts (old Studio's `frame`).
#[must_use]
pub fn fit(now: Framed, lanes: &Lanes, time: Option<(f64, f64)>, rows: Option<(f64, f64)>) -> Framed {
    let mut to = now;
    if let Some((t0, t1)) = time
        && t1 > t0
    {
        to.zoom = (lanes.width / (t1 - t0))
            .clamp(ZOOM_RANGE.0, ZOOM_RANGE.1)
            .clamp(MIN_ZOOM, MAX_ZOOM);
        to.scroll = t0.max(0.0);
    }
    if let Some((y0, y1)) = rows
        && y1 > y0
    {
        to.rows = (lanes.height / (y1 - y0)).clamp(MIN_ROWS, MAX_ROWS);
        to.top = (y0 * to.rows).max(0.0);
    }
    to
}

use timeline_view_model::commands::song_end;

/// The least start and the most end of `spans`.
fn span(spans: impl Iterator<Item = (f64, f64)>) -> Option<(f64, f64)> {
    spans.reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b)))
}

#[cfg(test)]
mod tests {
    use item::{Item, ItemId};
    use project::ProjectState;
    use timeline::{Pick, Range};
    use track::Track;

    use super::*;

    const DRUMS: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);

    /// Two tracks, 50 px each at the rows' zoom of one; a drum item 0-4 s,
    /// a bass item 6-10 s; lanes 1000 px across and 400 down.
    fn song() -> (ProjectState, Lanes) {
        let project = ProjectState::from_parts(
            [Track::new(DRUMS, "Drums"), Track::new(BASS, "Bass")],
            [
                Item::new(ItemId(10), DRUMS, "audio", 0.0, 4.0),
                Item::new(ItemId(11), BASS, "audio", 6.0, 4.0),
            ],
        );
        let lanes = Lanes {
            width: 1000.0,
            height: 400.0,
            rows: vec![(Some(DRUMS), 0.0, 50.0), (Some(BASS), 50.0, 50.0)],
        };
        (project, lanes)
    }

    fn with(actions: &[TimelineAction]) -> Timeline {
        actions
            .iter()
            .try_fold(Timeline::default(), |timeline, action| timeline.apply(action))
            .expect("applies")
    }

    fn applied(timeline: &Timeline, actions: &[TimelineAction]) -> Timeline {
        actions
            .iter()
            .try_fold(timeline.clone(), |timeline, action| timeline.apply(action))
            .expect("applies")
    }

    #[test]
    fn z_z_fits_the_whole_song_and_every_track_and_again_goes_back() {
        let (project, lanes) = song();
        let (mut history, start) = (History::default(), Timeline::default());
        let asked = frame(Zoom::All, &project, &start, &lanes, &mut history).expect("frames");
        let all = applied(&start, &asked);
        assert_eq!((all.view.zoom, all.view.scroll), (100.0, 0.0), "10 s in 1000 px");
        assert_eq!((all.view.rows, all.view.top), (4.0, 0.0), "two short tracks fill the lanes");
        let back = frame(Zoom::All, &project, &all, &lanes, &mut history).expect("frames");
        assert_eq!(
            Framed::of(&applied(&all, &back).view),
            Framed::of(&start.view),
            "again: back where it was"
        );
    }

    #[test]
    fn z_x_fits_the_song_across_only_and_z_v_every_track_down_only() {
        let (project, lanes) = song();
        let mut history = History::default();
        let start = with(&[TimelineAction::ScrollTracks { top: 20.0 }]);
        let across = applied(&start, &frame(Zoom::Song, &project, &start, &lanes, &mut history).expect("frames"));
        assert_eq!(
            (across.view.zoom, across.view.top, across.view.rows),
            (100.0, 20.0, 1.0),
            "down left as it was"
        );
        let down = applied(
            &start,
            &frame(Zoom::FitTracks, &project, &start, &lanes, &mut history).expect("frames"),
        );
        assert_eq!(
            (down.view.zoom, down.view.scroll),
            (start.view.zoom, start.view.scroll),
            "across left as it was"
        );
        assert_eq!((down.view.rows, down.view.top), (4.0, 0.0), "the two tracks fill the lanes");
        let many = Lanes {
            rows: (0..20).map(|n| (Some(TrackId(n)), f64::from(n as u32) * 50.0, 50.0)).collect(),
            ..lanes.clone()
        };
        let fitted = applied(
            &start,
            &frame(Zoom::FitTracks, &project, &start, &many, &mut history).expect("frames"),
        );
        assert_eq!(fitted.view.rows, 0.4, "1000 px of tracks in 400");
    }

    #[test]
    fn z_s_and_z_f_frame_the_selection_and_z_t_the_selected_tracks() {
        let (project, lanes) = song();
        let mut history = History::default();
        let picked = with(&[TimelineAction::SelectItems {
            items: vec![ItemId(11)],
            how: Pick::Only,
        }]);
        let s = applied(
            &picked,
            &frame(Zoom::Selection, &project, &picked, &lanes, &mut history).expect("frames"),
        );
        assert_eq!((s.view.zoom, s.view.scroll), (250.0, 6.0), "the bass item's 4 s in 1000 px");
        let timed = with(&[TimelineAction::SetTimeSelection {
            range: Some(Range { start: 2.0, end: 4.0 }),
        }]);
        let s = applied(
            &timed,
            &frame(Zoom::Selection, &project, &timed, &lanes, &mut history).expect("frames"),
        );
        assert_eq!((s.view.zoom, s.view.scroll), (500.0, 2.0), "the time selection first");
        let f = applied(
            &picked,
            &frame(Zoom::Items, &project, &picked, &lanes, &mut history).expect("frames"),
        );
        assert_eq!(
            (f.view.top, f.view.rows),
            (50.0 * 8.0, 8.0),
            "down to the bass's row, filling the lanes"
        );
        let tracks = with(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        }]);
        let t = applied(
            &tracks,
            &frame(Zoom::ToggleTracks, &project, &tracks, &lanes, &mut history).expect("frames"),
        );
        assert_eq!(
            (t.view.top, t.view.zoom),
            (0.0, tracks.view.zoom),
            "the drums' row; no time selection, across as it was"
        );
    }

    #[test]
    fn nothing_selected_is_said_and_z_h_falls_back_to_the_song() {
        let (project, lanes) = song();
        let (mut history, none) = (History::default(), Timeline::default());
        assert!(frame(Zoom::Selection, &project, &none, &lanes, &mut history).is_err());
        assert!(frame(Zoom::Items, &project, &none, &lanes, &mut history).is_err());
        assert_eq!(
            frame(Zoom::ToggleTracks, &project, &none, &lanes, &mut history),
            Err("select a track to zoom to".into())
        );
        let h = applied(
            &none,
            &frame(Zoom::ToggleHorizontal, &project, &none, &lanes, &mut history).expect("frames"),
        );
        assert_eq!(h.view.zoom, 100.0, "nothing selected: the whole song");
    }

    #[test]
    fn z_u_and_z_r_walk_back_and_forward_through_the_zooms() {
        let (project, lanes) = song();
        let (mut history, start) = (History::default(), Timeline::default());
        assert_eq!(
            frame(Zoom::Back, &project, &start, &lanes, &mut history),
            Ok(Vec::new()),
            "nowhere to go yet"
        );
        let across = applied(&start, &frame(Zoom::Song, &project, &start, &lanes, &mut history).expect("frames"));
        let back = applied(&across, &frame(Zoom::Back, &project, &across, &lanes, &mut history).expect("back"));
        assert_eq!(back.view.zoom, start.view.zoom);
        let forward = applied(
            &back,
            &frame(Zoom::Forward, &project, &back, &lanes, &mut history).expect("forward"),
        );
        assert_eq!(forward.view.zoom, across.view.zoom);
    }

    #[test]
    fn the_lanes_are_read_from_what_the_arrangement_published() {
        let rect = |x, y, w, h| tool::Rect { x, y, w, h };
        let geometry = tool::Geometry {
            view: "arrangement".into(),
            visible: rect(0.0, 0.0, 800.0, 600.0),
            anchors: vec![
                tool::Anchor::new("ruler", "ruler", rect(0.0, -66.0, 800.0, 26.0)),
                tool::Anchor::new("lane:1", "lane", rect(0.0, 0.0, 800.0, 120.0)).with("track", tool::Value::Num(1.0)),
                tool::Anchor::new("envelope:4", "envelope-lane", rect(0.0, 120.0, 800.0, 60.0)),
            ],
            ..tool::Geometry::default()
        };
        let lanes = Lanes::of(&geometry, 2.0).expect("lanes");
        assert_eq!(
            (lanes.width, lanes.height),
            (800.0, 600.0 - 30.0 - 66.0),
            "under the header, the ruler and its bands"
        );
        assert_eq!(
            lanes.rows,
            [(Some(DRUMS), 0.0, 60.0), (None, 60.0, 30.0)],
            "at the rows' zoom of one"
        );
    }
}
