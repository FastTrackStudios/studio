//! Hits where they play now, on the rows that show them (old Studio's hit
//! overlay): each edit group's events, mapped through its edit lanes to
//! where they're heard after an edit, on the track that's their class's
//! source and on every folder over it (a shut kit folder shows every
//! drum's; a drum's folder its own).

use std::collections::HashSet;

use editing::{Flag, Origin};
use project::ProjectState;
use track::TrackId;

/// A hit on a row: where it plays now, project seconds; its class (`Kick`);
/// whether it was placed by hand, is a ghost (half height) or is in doubt.
#[derive(Debug, Clone, PartialEq)]
pub struct HitMark {
    pub track: TrackId,
    pub group: editing::EditGroupId,
    pub id: editing::EventId,
    pub quantized: bool,
    pub at: f64,
    pub class: String,
    /// Found and not yet looked at (its flag outlined), or decided.
    pub auto: bool,
    pub hand: bool,
    pub ghost: bool,
    pub unsure: bool,
    /// How strong it plays its sample; none when it plays none.
    pub strength: Option<Strength>,
}

/// How strong a hit plays its sample, 1 to 127.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strength {
    pub plays: u8,
    /// Set by a hand, not as measured.
    pub set: bool,
}

/// Every hit of every edit group, on its source tracks' rows and their
/// folders', in order of row then time. A hit whose sound has gone (cut
/// away by an edit) plays nowhere and isn't shown.
#[must_use]
pub fn hit_marks(project: &ProjectState) -> Vec<HitMark> {
    let song = editing::service::Song {
        editing: project.editing.clone(),
        items: project.items.clone(),
        ..editing::service::Song::default()
    };
    let mut out = Vec::new();

    for group in project.editing.groups() {
        let playing = song.playing(group);
        let strengths = editing::strength::by_hit(&playing, group);
        let mut seen = HashSet::new();
        for event in &group.events {
            let Some(at) = playing.plays(event) else { continue };
            let mark = |track: TrackId| HitMark {
                track,
                group: group.id,
                id: event.id.clone(),
                quantized: event.placed.is_none() && (event.at - at).abs() > 1e-6,
                at,
                class: event.class.as_str().to_owned(),
                auto: event.origin == Origin::Auto && event.placed.is_none(),
                hand: event.placed.is_some(),
                ghost: event.flags.contains(&Flag::Ghost),
                unsure: event.flags.contains(&Flag::Unsure) || event.flags.contains(&Flag::Bleed),
                strength: strengths.get(&event.id).map(|strike| Strength {
                    plays: strike.strength(),
                    set: event.velocity.is_some(),
                }),
            };
            for source in group.sources(&event.class) {
                // Its source's row, and each folder over it.
                let mut at_track = Some(source.track);
                for _ in 0..64 {
                    let Some(track) = at_track else { break };
                    if seen.insert((track, &event.id)) {
                        out.push(mark(track));
                    }
                    at_track = project.tracks.get(track).and_then(|track| track.parent);
                }
            }
        }
    }
    out.sort_by(|a, b| a.track.cmp(&b.track).then(a.at.total_cmp(&b.at)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroup, EditGroupId, Event, EventId, GroupTrack, Preset};

    fn event(id: &str, class: &str, at: f64) -> Event {
        Event {
            id: EventId::new(id),
            class: ClassLabel::new(class),
            at,
            take: Default::default(),
            peak_db: -6.0,
            confidence: 1.0,
            heard: Default::default(),
            flags: Default::default(),
            origin: Origin::Auto,
            found_at: None,
            note: String::new(),
            ride: None,
            placed: None,
            velocity: None,
        }
    }

    #[test]
    fn swiping_a_take_exchanges_the_dim_and_editable_strokes() {
        use comping::{CompingAction, Lane, LaneId};
        use editing::passes::{Pass, Recording};
        use project::lanes::{LaneAction, Owner};
        let id = TrackId(2);
        let mut project = ProjectState::default();
        project.tracks = track::Tracks::from_tracks([track::Track::new(id, "Kick")]);
        let change = |action| {
            project::ProjectAction::Lanes(LaneAction {
                owner: Owner::Track(id),
                action,
            })
        };
        let choose = |lane| change(CompingAction::PlayLane { lane: LaneId(lane) });
        for n in 1..=2 {
            project = project
                .apply_all(&[change(CompingAction::AddLane {
                    lane: Lane::new(LaneId(n), n.to_string()),
                    at: None,
                })])
                .unwrap();
        }
        project = project.apply_all(&[choose(1)]).unwrap();
        let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::plain());
        group.tracks = vec![GroupTrack::new(id, [ClassLabel::new("Kick")])];
        let mut items = Vec::new();
        for n in 1..=2 {
            let source = format!("kick-{n}.wav");
            let mut hit = event(&source, "Kick", 1.);
            hit.take.0 = source.clone();
            let mut item = item::Item::new(item::ItemId(n), id, "audio", 0., 2.);
            item.lane = Some(LaneId(n));
            item.data = item::KindData::from([("source".into(), item::KindValue::Text(source))]);
            group.passes.push(Pass {
                ranges: vec![Recording::of(&item).unwrap()],
                settings: String::new(),
                complete: true,
                waiting: vec![hit].into(),
            });
            items.push(item);
        }
        project.items = item::Items::from_items(items);
        project.editing = editing::Editing::from_groups([group]);
        for n in [2, 1, 2] {
            project = project.apply_all(&[choose(n)]).unwrap();
            let marks = take_hits(&project, id, &project.comping(Owner::Track(id)));
            assert_eq!(marks.len(), 2);
            assert_eq!(marks.iter().find(|m| m.active).unwrap().lane, n as usize - 1);
            let playing = hit_marks(&project);
            assert_eq!(playing.len(), 1);
            assert_eq!(playing[0].id.0, format!("kick-{n}.wav"));
        }
    }

    #[test]
    fn a_hit_shows_on_its_source_and_every_folder_over_it() {
        let mut project = ProjectState::default();
        let (drums, kick, snare) = (TrackId(1), TrackId(2), TrackId(3));
        let under = |id, name: &str| track::Track {
            parent: Some(drums),
            ..track::Track::new(id, name)
        };
        project.tracks = track::Tracks::from_tracks(vec![track::Track::new(drums, "Drums"), under(kick, "Kick"), under(snare, "Snare")]);
        let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::plain());
        group.tracks = vec![
            GroupTrack::new(kick, [ClassLabel::new("Kick")]),
            GroupTrack::new(snare, [ClassLabel::new("Snare")]),
        ];
        group.events = vec![event("k1", "Kick", 1.0), event("s1", "Snare", 1.5)];
        project.editing = editing::Editing::from_groups([group]);
        let marks = hit_marks(&project);
        let on = |track: TrackId| {
            marks
                .iter()
                .filter(|mark| mark.track == track)
                .map(|mark| (mark.class.as_str(), mark.at))
                .collect::<Vec<_>>()
        };
        assert_eq!(on(kick), [("Kick", 1.0)], "a kick on the kick's row");
        assert_eq!(on(snare), [("Snare", 1.5)]);
        assert_eq!(on(drums), [("Kick", 1.0), ("Snare", 1.5)], "and both on the kit's folder");
    }

    #[test]
    fn stepping_and_quantizing_a_bass_selection_use_its_group_only() {
        let mut project = ProjectState::default();
        let mut group = EditGroup::new(EditGroupId(9), "Bass", Preset::plain());
        group.tracks = vec![GroupTrack::new(TrackId(1), [ClassLabel::new("Note")])];
        group.events = vec![event("a", "Note", 1.), event("b", "Note", 2.)];
        let zone = |id, origin| editing::Zone {
            id: editing::ZoneId(id),
            start: 1.,
            end: 2.,
            kind: editing::ZoneKind::Fill,
            origin,
            note: String::new(),
            grid: None,
        };
        group.zones = vec![zone(1, editing::ZoneOrigin::Approved), zone(2, editing::ZoneOrigin::Rejected)];
        project.editing = editing::Editing::from_groups([group]);
        assert_eq!(
            strips(&project),
            [Strip {
                track: TrackId(1),
                start: 1.,
                end: 2.,
                rate: None,
                warn: false
            }]
        );
        let marks = hit_marks(&project);
        let mut selected = Selection::one(&marks[0]);
        assert!(selected.step(&marks, false).is_some());
        assert!(selected.contains(&marks[1]));
        assert!(selected.step(&marks, true).is_some());
        let Some(Edit::Engine(asks)) = selected.timing(&project, Some(Quantize::default()), false) else {
            panic!("a quantize")
        };
        assert!(
            matches!(asks.as_slice(),[EngineAsk::Edit(EditRequest::SetUpLanes{reset:false,..}),EngineAsk::Edit(EditRequest::QuantizeEvents{group:EditGroupId(9),place,settings,..})] if settings.xfade_ms.is_none() && place.spans[0].contains(1.) && !place.spans[0].contains(2.))
        );
        let q = Quantize {
            xfade_ms: Some(10.),
            ..Default::default()
        };
        let Some(Edit::Engine(asks)) = selected.timing(&project, Some(q), false) else {
            panic!("a quantize")
        };
        assert!(matches!(asks.last(), Some(EngineAsk::Edit(EditRequest::QuantizeEvents{settings,..})) if settings.xfade_ms == Some(10.)));
        selected.ids.clear();
        assert!(selected.timing(&project, None, true).is_none());
    }

    #[test]
    fn a_bass_and_a_kit_can_share_an_event_name_on_their_parent() {
        let mut project = ProjectState::default();
        let parent = TrackId(3);
        let child = |id| track::Track {
            parent: Some(parent),
            ..track::Track::new(TrackId(id), "source")
        };
        project.tracks = track::Tracks::from_tracks(vec![track::Track::new(parent, "Tracks"), child(1), child(2)]);
        let group = |id, name: &str, event| {
            let mut group = EditGroup::new(EditGroupId(id), name, Preset::plain());
            group.tracks = vec![GroupTrack::new(TrackId(id), [ClassLabel::new(name)])];
            group.events = vec![event];
            group
        };
        let mut bass = event("one", "Bass", 1.0);
        bass.flags.insert(Flag::Bleed);
        let mut kick = event("one", "Kick", 2.0);
        kick.placed = Some(2.0);
        project.editing = editing::Editing::from_groups([group(1, "Bass", bass), group(2, "Kick", kick)]);
        let marks: Vec<_> = hit_marks(&project).into_iter().filter(|m| m.track == parent).collect();
        assert_eq!(marks.len(), 2);
        assert!(marks[0].unsure && marks[0].auto);
        assert!(marks[1].hand && !marks[1].auto);
    }
}

use crate::{Edit, editing_ui::EngineAsk, snapping::Snapping};
use core::cell::Cell;

use editing::{EditGroupId, EditRequest, EditingAction, EventId, EventMark, Shift, StrengthChange};
use tool::{Along, Geometry, Held, Point};

/// Only identities are selected. Times always come from the current playing lanes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub group: Option<EditGroupId>,
    pub ids: Vec<EventId>,
    /// A hand placement can stretch its neighbours. They still play off
    /// their recorded times after automatic edits have been cleared.
    pub cleared_auto: bool,
}

impl Selection {
    pub fn contains(&self, mark: &HitMark) -> bool {
        self.group == Some(mark.group) && self.ids.contains(&mark.id)
    }

    /// How strong the selected hits play, changed: one undo step.
    #[must_use]
    pub fn strength(&self, change: StrengthChange) -> Option<Edit> {
        let group = self.group.filter(|_| !self.ids.is_empty())?;
        Some(Edit::Engine(vec![EngineAsk::Edit(EditRequest::SetStrength {
            group,
            ids: self.ids.clone(),
            place: editing::Where::default(),
            classes: Vec::new(),
            change,
        })]))
    }

    /// Each `percent` of the way to its drum's middle strength.
    #[must_use]
    pub fn evened(&self, percent: f64) -> Option<Edit> {
        self.strength(StrengthChange::Even { percent })
    }

    /// Each as strong as it was played.
    #[must_use]
    pub fn as_played(&self) -> Option<Edit> {
        self.strength(StrengthChange::Measured)
    }

    fn one(mark: &HitMark) -> Self {
        Self {
            group: Some(mark.group),
            ids: vec![mark.id.clone()],
            cleared_auto: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    Flag,
    Foot,
    Marker,
    /// The marker alone, onto the hit near where it's let go.
    ToAHit,
    Marquee,
}

pub type Marker = (EditGroupId, EventId);

#[derive(Clone, Debug)]
pub struct Drag {
    event: Option<EventId>,
    start: Point,
    seconds: f64,
    group: EditGroupId,
    handle: Handle,
    hit: f64,
    snap: Snapping,
    /// How strong the pressed hit plays, where that can be dragged.
    strength: Option<u8>,
    /// Which way it went first: up or down is its strength, across its time.
    upright: Cell<Option<bool>>,
}

pub enum Press {
    Drag(Drag),
    Edit(Edit),
}

/// Reserve the flag strip and visible feet. Folder item tools keep the waveform body.
pub fn press(
    marks: &[HitMark],
    geometry: &Geometry,
    at: Point,
    held: Held,
    snap: Snapping,
    selected: &mut Selection,
    double: bool,
) -> Option<Press> {
    selected.cleared_auto = false;
    let lane = geometry.at(at).into_iter().find(|a| a.kind == "lane")?;
    let track = TrackId(lane.num("track") as u64);
    let y = at.y - lane.rect.y;
    let head = geometry
        .anchors
        .iter()
        .find(|a| a.kind == "take-lane" && a.parent.as_ref() == Some(&lane.id))
        .map_or(lane.rect.h, |a| a.rect.y - lane.rect.y);
    if y >= head {
        return None;
    }
    let foot = head > 30. && y >= head - 8.;
    if !foot && y > 10.0 {
        return None;
    }
    let seconds = geometry.to_unit(Along::X, "seconds", at.x)?;
    let row = &marks[marks.partition_point(|m| m.track < track)..marks.partition_point(|m| m.track <= track)];
    let first = row.first()?;
    let distance = |m: &HitMark| {
        geometry
            .to_px(Along::X, "seconds", m.at)
            .map_or(f64::INFINITY, |x| (x - at.x).abs())
    };
    let from = geometry.to_unit(Along::X, "seconds", at.x - 6.)?;
    let to = geometry.to_unit(Along::X, "seconds", at.x + 6.)?;
    let nearby = &row[row.partition_point(|m| m.at < from)..row.partition_point(|m| m.at <= to)];
    let nearest = nearby
        .iter()
        .filter(|m| !foot || !m.ghost)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .filter(|m| distance(m) <= 6.);
    let Some(mark) = nearest else {
        if foot || held.ctrl || held.alt || held.shift {
            return None;
        }
        if double && row.iter().all(|m| m.group == first.group && m.class == first.class) {
            return Some(Press::Edit(Edit::Engine(vec![EngineAsk::Edit(EditRequest::AddSnappedEvent {
                group: first.group,
                class: editing::ClassLabel::new(&first.class),
                at: seconds,
                now: true,
                snap: true,
                note: String::new(),
            })])));
        }
        *selected = Selection::default();
        return Some(Press::Drag(Drag {
            start: at,
            seconds,
            group: first.group,
            event: None,
            handle: Handle::Marquee,
            hit: seconds,
            snap,
            strength: None,
            upright: Cell::new(None),
        }));
    };
    if held.alt || held.shift {
        let id = mark.group;
        let ids = vec![mark.id.clone()];
        let action = if held.alt {
            *selected = Selection::default();
            EditingAction::RemoveEditEvents { id, ids }
        } else {
            EditingAction::MarkEvents {
                id,
                ids,
                mark: EventMark {
                    approve: Some(true),
                    ..Default::default()
                },
            }
        };
        return Some(Press::Edit(Edit::Engine(vec![EngineAsk::Editing(action)])));
    }
    if !selected.contains(mark) {
        *selected = Selection::one(mark);
    }
    // As every value: two presses put it back to its own, the measured one.
    if double && !foot && !held.ctrl && mark.strength.is_some_and(|strength| strength.set) {
        return Some(Press::Edit(selected.strength(StrengthChange::Measured)?));
    }
    let handle = if held.ctrl {
        Handle::Marker
    } else if foot {
        Handle::Foot
    } else {
        Handle::Flag
    };
    Some(Press::Drag(Drag {
        start: at,
        seconds,
        group: mark.group,
        event: Some(mark.id.clone()),
        handle,
        hit: mark.at,
        snap,
        strength: mark.strength.filter(|_| handle == Handle::Flag).map(|strength| strength.plays),
        upright: Cell::new(None),
    }))
}

impl Drag {
    /// Of a marker with no hit under it (at one of `lone`, where they play)
    /// only the marker moves: there's nothing heard that is its.
    #[must_use]
    pub fn alone_at(mut self, lone: &[Marker]) -> Drag {
        if self.handle == Handle::Flag
            && lone
                .iter()
                .any(|(group, id)| *group == self.group && self.event.as_ref() == Some(id))
        {
            self.handle = Handle::ToAHit;
        }
        self
    }

    /// How much stronger (or weaker, below 0) the hits dragged to `at` get,
    /// one for every pixel up; none while they're dragged in time.
    #[must_use]
    pub fn stronger(&self, at: Point) -> Option<i16> {
        let now = self.strength?;
        let (across, up) = (at.x - self.start.x, self.start.y - at.y);
        if self.upright.get().is_none() && across.hypot(up) >= 4. {
            self.upright.set(Some(up.abs() > across.abs()));
        }
        (self.upright.get() == Some(true)).then(|| (i16::from(now) + up.round() as i16).clamp(1, 127) - i16::from(now))
    }

    /// What the drag says beside the pointer: the pressed hit's strength as
    /// it was and as it gets.
    #[must_use]
    pub fn strength_said(&self, at: Point) -> Option<String> {
        let (now, more) = (i16::from(self.strength?), self.stronger(at)?);
        Some(match more {
            0 => format!("Strength {now}"),
            _ => format!("Strength {now} → {}", now + more),
        })
    }

    pub fn target(&self, geometry: &Geometry, at: Point) -> Option<f64> {
        let to = self.hit + geometry.to_unit(Along::X, "seconds", at.x)? - self.seconds;
        Some(match self.handle {
            Handle::Flag | Handle::Foot => self.snap.place(self.hit, to),
            Handle::Marker | Handle::ToAHit | Handle::Marquee => to.max(0.),
        })
    }

    pub fn release(self, marks: &[HitMark], geometry: &Geometry, at: Point, selected: &mut Selection) -> Option<Edit> {
        if let Some(more) = self.stronger(at) {
            return (more != 0).then(|| selected.strength(StrengthChange::By { velocity: more }))?;
        }
        if (at.x - self.start.x).abs() < 2. {
            return None;
        }
        let to = self.target(geometry, at)?;
        if self.handle == Handle::Marquee {
            let tracks: HashSet<_> = geometry
                .of_kind("lane")
                .filter(|a| a.rect.y <= self.start.y.max(at.y) && a.rect.y + a.rect.h >= self.start.y.min(at.y))
                .map(|a| TrackId(a.num("track") as u64))
                .collect();
            let span = self.seconds.min(to)..=self.seconds.max(to);
            // A folder can hold separate passes, each an edit group. Choose
            // the first one reached on the pressed row inside the marquee.
            let pressed = crate::tools::pointer_at(geometry, self.start).0.track?;
            let group = marks
                .iter()
                .filter(|m| m.track == pressed && span.contains(&m.at))
                .min_by(|a, b| (a.at - self.seconds).abs().total_cmp(&(b.at - self.seconds).abs()))
                .map_or(self.group, |m| m.group);
            let mut ids: Vec<_> = marks
                .iter()
                .filter(|m| m.group == group && tracks.contains(&m.track) && span.contains(&m.at))
                .map(|m| m.id.clone())
                .collect();
            ids.sort();
            ids.dedup();
            *selected = Selection {
                group: Some(group),
                ids,
                cleared_auto: false,
            };
            return None;
        }
        self.movement(to, selected)
    }

    fn movement(&self, target: f64, selected: &Selection) -> Option<Edit> {
        let group = self.group;
        if selected.ids.is_empty() || selected.group != Some(group) || (target - self.hit).abs() < 1e-9 {
            return None;
        }
        let to = Shift::By {
            ms: (target - self.hit) * 1000.,
        };
        let ids = selected.ids.clone();
        let mut asks = Vec::new();
        match self.handle {
            Handle::Marker => asks.extend(
                ids.into_iter()
                    .map(|event| EngineAsk::Editing(EditingAction::MoveEvent { id: group, event, to })),
            ),
            Handle::ToAHit => asks.push(EngineAsk::Edit(EditRequest::MoveMarker {
                group,
                id: self.event.clone()?,
                to,
                snap: true,
            })),
            Handle::Flag | Handle::Foot => {
                asks.push(EngineAsk::Edit(EditRequest::SetUpLanes { group, reset: false }));
                if self.handle == Handle::Flag {
                    asks.push(EngineAsk::Edit(EditRequest::Place {
                        group,
                        ids,
                        to,
                        snap: false,
                    }));
                } else {
                    asks.extend(ids.into_iter().map(|id| EngineAsk::Edit(EditRequest::Stretch { group, id, to })));
                }
            }
            Handle::Marquee => return None,
        }
        Some(Edit::Engine(asks))
    }
}

#[cfg(test)]
mod gestures {
    use super::*;
    use tool::{Anchor, Axis, Rect, Value};
    #[test]
    fn flag_foot_correction_and_marquee_use_the_same_lane() {
        let geometry = Geometry {
            axes: vec![Axis {
                along: Along::X,
                unit: "seconds".into(),
                points: vec![(0., 0.), (100., 1.)],
            }],
            anchors: vec![
                Anchor::new(
                    "track",
                    "lane",
                    Rect {
                        x: 0.,
                        y: 0.,
                        w: 500.,
                        h: 60.,
                    },
                )
                .with("track", Value::Num(1.)),
            ],
            ..Default::default()
        };
        let group = EditGroupId(1);
        let mark = |at, id: &str| HitMark {
            track: TrackId(1),
            group,
            id: EventId::new(id),
            at,
            class: "Bass".into(),
            auto: true,
            hand: false,
            quantized: false,
            ghost: false,
            unsure: false,
            strength: None,
        };
        let marks = [mark(1., "a"), mark(2., "b")];
        let mut selected = Selection::default();
        let point = |x, y| Point { x, y };
        let get = |x, y, held, s: &mut Selection| press(&marks, &geometry, point(x, y), held, Snapping::FREE, s, false).unwrap();
        let drag = |p| match p {
            Press::Drag(d) => d,
            Press::Edit(_) => panic!("expected drag"),
        };
        let plain = Held::default();
        let mut earlier = mark(0.2, "other");
        earlier.group = EditGroupId(2);
        let passes = [earlier, marks[0].clone(), marks[1].clone()];
        let second = drag(press(&passes, &geometry, point(75., 4.), plain, Snapping::FREE, &mut selected, false).unwrap());
        assert!(second.release(&passes, &geometry, point(215., 40.), &mut selected).is_none());
        assert_eq!(selected.group, Some(group));
        assert_eq!(selected.ids.len(), 2);
        let marquee = drag(get(75., 4., plain, &mut selected));
        assert!(marquee.release(&marks, &geometry, point(215., 50.), &mut selected).is_none());
        assert_eq!(selected.ids.len(), 2);
        let mut moved = |y, held| {
            let d = drag(get(100., y, held, &mut selected));
            let Some(Edit::Engine(asks)) = d.release(&marks, &geometry, point(125., y), &mut selected) else {
                panic!("expected engine edit")
            };
            asks
        };
        assert!(
            matches!(moved(3.,plain).as_slice(),[_,EngineAsk::Edit(EditRequest::Place{ids,to:Shift::By{ms:250.},snap:false,..})] if ids.len()==2)
        );
        assert!(matches!(
            moved(56., plain).as_slice(),
            [
                _,
                EngineAsk::Edit(EditRequest::Stretch { .. }),
                EngineAsk::Edit(EditRequest::Stretch { .. })
            ]
        ));
        assert!(matches!(
            moved(3., Held { ctrl: true, ..plain }).as_slice(),
            [
                EngineAsk::Editing(EditingAction::MoveEvent { .. }),
                EngineAsk::Editing(EditingAction::MoveEvent { .. })
            ]
        ));
        // One with no hit under it takes nothing heard with it, and lands
        // on the hit near where it's let go.
        let mut one = Selection::default();
        let start = drag(get(100., 3., plain, &mut one));
        one.ids.push(EventId::new("b"));
        assert!(matches!(
            start
                .clone()
                .alone_at(&[(EditGroupId(2), EventId::new("a")), (group, EventId::new("b"))])
                .handle,
            Handle::Flag
        ));
        let alone = start.alone_at(&[(group, EventId::new("a"))]);
        let Some(Edit::Engine(asks)) = alone.release(&marks, &geometry, point(125., 3.), &mut one) else {
            panic!("expected engine edit")
        };
        assert!(
            matches!(asks.as_slice(),[EngineAsk::Edit(EditRequest::MoveMarker{id,to:Shift::By{ms:250.},snap:true,..})] if id.0=="a"),
            "{asks:?}"
        );
        assert!(
            matches!(get(100.,3.,Held{shift:true,..plain},&mut selected),Press::Edit(Edit::Engine(a)) if matches!(a.as_slice(),[EngineAsk::Editing(EditingAction::MarkEvents{..})]))
        );
        assert!(
            matches!(get(100.,3.,Held{alt:true,..plain},&mut selected),Press::Edit(Edit::Engine(a)) if matches!(a.as_slice(),[EngineAsk::Editing(EditingAction::RemoveEditEvents{..})]))
        );
        assert!(
            matches!(press(&marks,&geometry,point(150.,4.),plain,Snapping::FREE,&mut selected,true),Some(Press::Edit(Edit::Engine(a))) if matches!(a.as_slice(),[EngineAsk::Edit(EditRequest::AddSnappedEvent{..})]))
        );
    }

    #[test]
    fn a_flag_dragged_up_is_stronger_and_two_presses_put_it_back() {
        let geometry = Geometry {
            axes: vec![Axis {
                along: Along::X,
                unit: "seconds".into(),
                points: vec![(0., 0.), (100., 1.)],
            }],
            anchors: vec![
                Anchor::new(
                    "track",
                    "lane",
                    Rect {
                        x: 0.,
                        y: 0.,
                        w: 500.,
                        h: 60.,
                    },
                )
                .with("track", Value::Num(1.)),
            ],
            ..Default::default()
        };
        let mark = |at, id: &str, set| HitMark {
            track: TrackId(1),
            group: EditGroupId(1),
            id: EventId::new(id),
            at,
            class: "Kick".into(),
            auto: true,
            hand: false,
            quantized: false,
            ghost: false,
            unsure: false,
            strength: Some(Strength { plays: 80, set }),
        };
        let marks = [mark(1., "a", false), mark(2., "b", true)];
        let point = |x, y| Point { x, y };
        let mut selected = Selection::default();
        let mut down = |x, double| {
            let press = press(
                &marks,
                &geometry,
                point(x, 4.),
                Held::default(),
                Snapping::FREE,
                &mut selected,
                double,
            );
            (press.expect("a press"), selected.clone())
        };
        let drag = |press| match press {
            Press::Drag(drag) => drag,
            Press::Edit(_) => panic!("expected a drag"),
        };
        let (pressed, mut of) = down(100., false);
        let up = drag(pressed);
        assert_eq!(up.strength_said(point(101., 2.)), None, "not yet a drag");
        assert_eq!(up.strength_said(point(103., -16.)).as_deref(), Some("Strength 80 → 100"));
        // Once it's the strength, going across is no move in time.
        let edit = up.release(&marks, &geometry, point(180., -96.), &mut of);
        let Some(Edit::Engine(asks)) = edit else { panic!("an edit") };
        assert!(
            matches!(asks.as_slice(), [EngineAsk::Edit(EditRequest::SetStrength { ids, change: StrengthChange::By { velocity: 47 }, .. })] if ids == &[EventId::new("a")]),
            "{asks:?}"
        );
        // Across first is its time, as before.
        let (pressed, mut of) = down(100., false);
        let across = drag(pressed);
        assert_eq!(across.strength_said(point(120., 6.)), None);
        let Some(Edit::Engine(asks)) = across.release(&marks, &geometry, point(125., 40.), &mut of) else {
            panic!("an edit")
        };
        assert!(matches!(asks.last(), Some(EngineAsk::Edit(EditRequest::Place { .. }))), "{asks:?}");
        let (back, _) = down(200., true);
        assert!(
            matches!(&back, Press::Edit(Edit::Engine(asks)) if matches!(asks.as_slice(), [EngineAsk::Edit(EditRequest::SetStrength { change: StrengthChange::Measured, .. })]))
        );
        assert!(matches!(down(100., true).0, Press::Drag(_)), "nothing set, nothing put back");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantize {
    pub grid: u32,
    pub strength: f64,
    pub xfade_ms: Option<f64>,
    pub open: bool,
}

impl Default for Quantize {
    fn default() -> Self {
        Self {
            grid: 16,
            strength: 1.,
            xfade_ms: None,
            open: false,
        }
    }
}

impl Selection {
    /// The same stroke can appear on several rows. Walk it only once.
    pub fn step(&mut self, marks: &[HitMark], back: bool) -> Option<Edit> {
        let edge = marks
            .iter()
            .filter(|m| self.contains(m))
            .map(|m| m.at)
            .reduce(if back { f64::min } else { f64::max })?;
        let next = marks
            .iter()
            .filter(|m| Some(m.group) == self.group && if back { m.at < edge } else { m.at > edge })
            .min_by(|a, b| (a.at - edge).abs().total_cmp(&(b.at - edge).abs()))?;
        *self = Self::one(next);
        Some(timeline::TimelineAction::SetEditCursor { at: next.at }.into())
    }

    /// Quantize reads recorded positions. Revert resolves its seams in playing time.
    pub fn timing(&mut self, project: &ProjectState, quantize: Option<Quantize>, clear_auto_first: bool) -> Option<Edit> {
        let group = self.group?;
        let kit = project.editing.group(group)?;
        let song = editing::service::Song {
            editing: project.editing.clone(),
            items: project.items.clone(),
            ..Default::default()
        };
        let playing = song.playing(kit);
        let mut times = Vec::new();
        let mut automated = false;
        for id in &self.ids {
            let event = kit.event(id)?;
            let at = playing.plays(event)?;
            automated |= event.placed.is_none() && (event.at - at).abs() > 1e-6;
            times.push(if quantize.is_some() { event.at } else { at });
        }
        times.sort_by(f64::total_cmp);
        let place = editing::Where::span((*times.first()? - 0.0001).max(0.), times.last()? + 0.001);
        let mut asks = Vec::new();
        let keep_manual = clear_auto_first && automated && !self.cleared_auto;
        self.cleared_auto = keep_manual;
        let request = if let Some(q) = quantize {
            asks.push(EngineAsk::Edit(EditRequest::SetUpLanes { group, reset: false }));
            EditRequest::QuantizeEvents {
                group,
                place,
                settings: editing::Patch {
                    grid: Some(q.grid),
                    strength: Some(q.strength),
                    xfade_ms: q.xfade_ms,
                    ..Default::default()
                },
                lock: None,
                plan: Vec::new(),
            }
        } else {
            EditRequest::Revert {
                group,
                place,
                hold: false,
                keep_manual,
            }
        };
        asks.push(EngineAsk::Edit(request));
        Some(Edit::Engine(asks))
    }
}

/// A fill or exception across the group, or a rate on an edit lane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    pub rate: Option<f64>,
    pub warn: bool,
}

pub fn strips(project: &ProjectState) -> Vec<Strip> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for group in project.editing.groups() {
        for member in &group.tracks {
            let mut tracks = Vec::new();
            let mut current = Some(member.track);
            while let Some(id) = current {
                if tracks.contains(&id) {
                    break;
                }
                tracks.push(id);
                current = project.tracks.get(id).and_then(|t| t.parent);
            }
            let mut add = |start: f64, end: f64, rate: Option<f64>, warn: bool| {
                for &track in &tracks {
                    if seen.insert((track, start.to_bits(), end.to_bits(), rate.map(f64::to_bits), warn)) {
                        out.push(Strip {
                            track,
                            start,
                            end,
                            rate,
                            warn,
                        });
                    }
                }
            };
            for zone in group.zones.iter().filter(|z| z.holds()) {
                add(
                    zone.start,
                    zone.end,
                    None,
                    zone.origin == editing::ZoneOrigin::Auto || zone.kind == editing::ZoneKind::Protect,
                );
            }
            if let Some(lanes) = member.lanes {
                for item in project
                    .items
                    .on(member.track)
                    .filter(|i| i.lane == Some(lanes.edit) && (i.rate - 1.).abs() > 1e-6)
                {
                    add(item.position, item.end(), Some(item.rate), false);
                }
            }
        }
    }
    out
}

/// The original attacks on open takes. These are references for swiping,
/// separate from the selectable strokes of the playing row.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeHit {
    pub lane: usize,
    pub at: f64,
    pub class: editing::ClassLabel,
    pub active: bool,
    pub ghost: bool,
}

#[must_use]
pub fn take_hits(project: &ProjectState, track: TrackId, display: &comping::Comping) -> Vec<TakeHit> {
    use project::lanes::Owner;
    let mut out = Vec::new();
    for group in project.editing.groups() {
        for pass in &group.passes {
            for range in &pass.ranges {
                if range.track != track && !project.tracks.is_within(range.track, track) {
                    continue;
                }
                let Some(stack) = project.compings.get(Owner::Track(range.track)) else {
                    continue;
                };
                let segments = stack.segments();
                for item in project.items.on(range.track).filter(|i| range.matches(i)) {
                    let Some(index) = stack.lanes().iter().position(|l| Some(l.id) == item.lane) else {
                        continue;
                    };
                    let Some(lane) = comping::matching_pass(stack, index, display) else {
                        continue;
                    };
                    for e in pass
                        .waiting
                        .iter()
                        .chain(&group.events)
                        .filter(|e| range.holds(e) && item.position <= e.at && e.at < item.end())
                    {
                        out.push(TakeHit {
                            lane,
                            at: e.at,
                            class: e.class.clone(),
                            ghost: e.flags.contains(&Flag::Ghost),
                            active: segments
                                .iter()
                                .any(|s| Some(s.lane) == item.lane && s.start <= e.at && e.at < s.end),
                        });
                    }
                }
            }
        }
    }
    out
}
