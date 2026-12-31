//! Envelope lanes, by the pointer: a point added where Shift+click lands,
//! a point dragged to a new time and value, as the automation actions they
//! are. A lane's height is 0 at its foot and 1 at its top; values go
//! through the lane's own scale (a volume lane is a fader's).

use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime};
use curve::{Point, Shape};
use project::{ProjectState, Unwritten};

use crate::{Edit, lane_value, value_at_lane};

pub fn master_shown(project: &ProjectState, view: &timeline::View) -> bool {
    view.master.unwrap_or_else(|| {
        view.automation
            && project
                .automation
                .envelopes()
                .iter()
                .any(|env| env.visible && lane_track(project, env) == Some(mixer::StripId::MASTER))
    })
}

pub fn mute_address(strip: mixer::StripId) -> parameters::Address {
    match strip {
        mixer::StripId::Track(id) => automation::Target::Mute(id).into(),
        mixer::StripId::Master(_) => parameters::Address::new(parameters::Holder::Master, parameters::strip::MUTE),
    }
}

/// How close, in pixels, a press must be to a point to take hold of it.
pub const POINT_PX: f64 = 6.0;

/// `at`, counted as `envelope` counts its time, in the lanes' seconds.
pub fn seconds_of(project: &ProjectState, envelope: &Envelope, at: f64) -> f64 {
    match envelope.time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => project.tempo.seconds_at(time::Beats(at)).0,
    }
}

/// The lanes' `seconds`, as `envelope` counts its time.
pub fn time_of(project: &ProjectState, envelope: &Envelope, seconds: f64) -> f64 {
    match envelope.time {
        EnvelopeTime::Seconds => seconds,
        EnvelopeTime::Beats => project.tempo.beats_at(time::Seconds(seconds)).0,
    }
}

/// The track `envelope`'s lane is under: its own, a send's source, an
/// effect's on its chain. The master has its own row. None for
/// an item's, which counts its time from the item.
pub fn lane_track(project: &ProjectState, envelope: &Envelope) -> Option<mixer::StripId> {
    use parameters::Holder;
    let on_an_item = match envelope.target.holder {
        Holder::Item(_) | Holder::Take { .. } => true,
        Holder::Slot(block) => matches!(project.effects.block(block), Some((effect_chains::Owner::Item(_), ..))),
        _ => false,
    };
    match project.mode_owner(&envelope.target).filter(|_| !on_an_item)? {
        automation::ModeOwner::Track(track) => Some(track.into()),
        automation::ModeOwner::Master => Some(mixer::StripId::MASTER),
    }
}

/// The point of envelope `id` under the pointer at `seconds` and lane
/// height `lane`, within [`POINT_PX`] across and down (the lane `height`
/// pixels tall), at `pixels_per_second`: the nearest, by its index.
pub fn point_at(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64, pixels_per_second: f64, height: f64) -> Option<usize> {
    let envelope = project.automation.get(id)?;
    envelope
        .points
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let dx = (seconds_of(project, envelope, point.at) - seconds) * pixels_per_second;
            let dy = (lane_value(&envelope.target, point.value) - lane) * height;
            (index, dx.hypot(dy))
        })
        .filter(|(_, distance)| *distance <= POINT_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Whether point `index` of envelope `id` has another so close before or
/// after it, at `pixels_per_second`, that a hand on the curve means the
/// curve and not this one of its points (a ride is full of them).
pub fn is_crowded(project: &ProjectState, id: EnvelopeId, index: usize, pixels_per_second: f64) -> bool {
    let Some(envelope) = project.automation.get(id) else {
        return false;
    };
    let across = |index: usize| Some(seconds_of(project, envelope, envelope.points.get(index)?.at) * pixels_per_second);
    let beside = [index.checked_sub(1), Some(index + 1)];
    across(index).is_some_and(|own| {
        let mut others = beside.into_iter().flatten().filter_map(across);
        others.any(|other| (other - own).abs() < 4.0 * POINT_PX)
    })
}

/// Whether the pointer is on envelope `id`'s curve: within [`POINT_PX`] of
/// it up or down, the lane `height` pixels tall. Never where an automation
/// item plays: the line there is the item's.
pub fn on_curve(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64, height: f64) -> bool {
    let Some(envelope) = project.automation.get(id) else {
        return false;
    };
    let at = time_of(project, envelope, seconds);
    if project.automation_items.on(id).any(|item| !item.muted && item.contains(at)) {
        return false;
    }
    curve_lane(project, id, seconds).is_some_and(|curve| (curve - lane).abs() * height <= POINT_PX)
}

/// The two real points a segment joins, excluding the flat extensions.
pub(crate) fn segment(project: &ProjectState, env: &Envelope, seconds: f64) -> Option<(automation::PointId, automation::PointId)> {
    let time = time_of(project, env, seconds);
    let next = env.points.partition_point(|point| point.at <= time);
    Some((*env.point_ids.get(next.checked_sub(1)?)?, *env.point_ids.get(next)?))
}

/// The lane height envelope `id`'s curve is at.
pub fn curve_lane(project: &ProjectState, id: EnvelopeId, seconds: f64) -> Option<f64> {
    let envelope = project.automation.get(id)?;
    let value = envelope.value_at(time_of(project, envelope, seconds));
    Some(lane_value(
        &envelope.target,
        value.unwrap_or_else(|| automation::neutral(&envelope.target)),
    ))
}

/// Point `index` of envelope `id` back at its parameter's default, at its
/// own time. None when it's there.
pub fn reset_point(project: &ProjectState, id: EnvelopeId, index: usize) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let (old, point) = (envelope.points.get(index)?, *envelope.point_ids.get(index)?);
    let to = Point {
        value: automation::neutral(&envelope.target),
        ..*old
    };
    (to != *old).then(|| Edit::Project(AutomationAction::MovePoint { id, point, to }.into()))
}

/// The point's musical position, including tempo and meter changes.
pub fn position(project: &ProjectState, env: &Envelope, point: &Point) -> String {
    project.tempo.bar_at(time::Seconds(seconds_of(project, env, point.at))).to_string()
}

/// A window's copy. Points are relative to the first, in the lane's timebase.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    pub id: EnvelopeId,
    source: parameters::Address,
    time: EnvelopeTime,
    seconds: Vec<f64>,
    pub points: Vec<Point>,
}

impl Copied {
    pub fn of(project: &ProjectState, set: &automation::PointSet) -> Option<Self> {
        let env = project.automation.get(set.envelope)?;
        let ids: std::collections::BTreeSet<_> = set.ids.iter().collect();
        let mut points: Vec<_> = env.identified().filter_map(|(id, p)| ids.contains(&id).then_some(*p)).collect();
        let first = points.first()?.at;
        let seconds = points
            .iter()
            .map(|p| seconds_of(project, env, p.at) - seconds_of(project, env, first))
            .collect();
        for p in &mut points {
            p.at -= first;
        }
        Some(Self {
            id: env.id,
            source: env.target.clone(),
            time: env.time,
            seconds,
            points,
        })
    }

    pub fn paste(&self, project: &ProjectState, cursor: f64) -> Option<AutomationAction> {
        self.paste_into(project, self.id, cursor)
    }

    /// A beat selection keeps its beat offsets between musical lanes.
    /// Across timebases, keep the elapsed seconds heard at copy time.
    pub fn paste_into(&self, project: &ProjectState, id: EnvelopeId, cursor: f64) -> Option<AutomationAction> {
        let env = project.automation.get(id)?;
        if self.source.parameter != env.target.parameter
            && !(automation::edits::is_gain(&self.source) && automation::edits::is_gain(&env.target))
        {
            return None;
        }
        self.converted(project, env, cursor, automation::edits::Convert::Plain)
    }

    /// The destination lane's own menu names a change of scale explicitly.
    /// Ordinary paste remains limited to matching controls.
    pub fn here(&self, project: &ProjectState, id: EnvelopeId, seconds: f64) -> Option<(&'static str, Edit)> {
        if let Some(action) = self.paste_into(project, id, seconds) {
            return Some(("Copy points here", Edit::Project(action.into())));
        }
        let env = project.automation.get(id)?;
        if !automation::stretch::is_continuous(env)
            || !automation::stretch::is_continuous(project.automation.get(self.id)?)
            || [&self.source, &env.target]
                .iter()
                .any(|address| matches!(automation::Target::from_address(address), Some(automation::Target::Other { .. })))
        {
            return None;
        }
        let action = self.converted(project, env, seconds, automation::edits::Convert::Normalised)?;
        Some(("Fit points here", Edit::Project(action.into())))
    }

    fn converted(
        &self,
        project: &ProjectState,
        env: &Envelope,
        cursor: f64,
        convert: automation::edits::Convert,
    ) -> Option<AutomationAction> {
        let id = env.id;
        let at = time_of(project, env, cursor);
        let mut points = automation::edits::convert_points(&self.points, &self.source, &env.target, convert).ok()?;
        if env.time != self.time {
            for (point, offset) in points.iter_mut().zip(&self.seconds) {
                point.at = time_of(project, env, cursor + offset) - at;
            }
        }
        Some(AutomationAction::PasteSpan {
            id,
            points,
            at,
            replace: false,
        })
    }
}

/// Cycle the strip's visible lanes, selecting the point nearest the edit cursor.
pub fn next_lane(project: &ProjectState, presence: &timeline::Presence, strip: mixer::StripId) -> Option<Edit> {
    let mut lanes = project
        .automation
        .envelopes()
        .iter()
        .filter(|env| env.visible && !env.points.is_empty() && lane_track(project, env) == Some(strip));
    let first = lanes.clone().next()?;
    let selected = presence.envelope_points.as_ref().map(|set| set.envelope);
    let env = lanes
        .find(|env| Some(env.id) == selected)
        .and_then(|_| lanes.next())
        .unwrap_or(first);
    let distance = |p: &Point| (seconds_of(project, env, p.at) - presence.edit_cursor).abs();
    let (point, _) = env.identified().min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))?;
    Some(Edit::Timeline(timeline::TimelineAction::SelectEnvelopePoints {
        set: automation::PointSet {
            envelope: env.id,
            ids: vec![point],
        },
        how: timeline::Pick::Only,
    }))
}

/// Keys local to a point selection. Deltas use the same units as the point plans.
pub fn key(project: &ProjectState, set: &automation::PointSet, key: &str, held: tool::Held) -> Option<Edit> {
    use automation::{AutomationAction as A, Pivot};
    use timeline::{Pick, TimelineAction};
    let id = set.envelope;
    let env = project.automation.get(id)?;
    let select = |ids| {
        Edit::Timeline(TimelineAction::SelectEnvelopePoints {
            set: automation::PointSet { envelope: id, ids },
            how: Pick::Only,
        })
    };
    if held.ctrl || held.meta {
        return match key {
            "a" => Some(select(env.point_ids.clone())),
            "c" => Some(Edit::Timeline(TimelineAction::CopyEnvelopePoints)),
            "v" => Some(Edit::Timeline(TimelineAction::PasteEnvelopePoints)),
            _ => None,
        };
    }

    let mut set = set.clone();
    let known: std::collections::BTreeSet<_> = env.point_ids.iter().collect();
    set.ids.retain(|p| known.contains(p));
    let first = *set.ids.first()?;
    let step = if automation::edits::is_gain(&env.target) { 0.5 } else { 0.01 };
    let action = match key {
        "ArrowUp" | "ArrowDown" if held.alt && set.ids.len() > 1 => {
            let by = if key == "ArrowUp" { step } else { -step };
            A::TiltPoints {
                set,
                left_by: if held.shift { by } else { 0. },
                right_by: if held.shift { 0. } else { by },
            }
        }
        _ if held.alt => return None,
        "Escape" => return Some(select(Vec::new())),
        "[" | "]" | "{" | "}" => {
            let last = env.index_of(*set.ids.last()?)?;
            let index = if key == "[" || key == "{" {
                last.saturating_sub(1)
            } else {
                (last + 1).min(env.point_ids.len() - 1)
            };
            let point = env.point_ids[index];
            if !held.shift {
                return Some(select(vec![point]));
            }
            if !set.ids.contains(&point) {
                set.ids.push(point);
            }
            return Some(select(set.ids));
        }
        "Delete" | "Backspace" => {
            return Some(Edit::Together(
                set.ids.iter().map(|&point| A::DeletePoint { id, point }.into()).collect(),
            ));
        }
        "ArrowUp" | "ArrowDown" if held.shift => A::ScalePoints {
            set,
            factor: if key == "ArrowUp" { 1.25 } else { 0.8 },
            pivot: Pivot::Centre,
        },
        "ArrowUp" | "ArrowDown" => A::MovePoints {
            set,
            by_time: 0.,
            by_value: if key == "ArrowUp" { step } else { -step },
        },
        "ArrowLeft" | "ArrowRight" => A::MovePoints {
            set,
            by_time: if key == "ArrowRight" { 0.01 } else { -0.01 },
            by_value: 0.,
        },
        "1" | "2" | "3" | "4" | "5" | "6" => A::SetShapes {
            set,
            shape: Shape::from_reaper(i32::from(key.as_bytes()[0] - b'1')),
            tension: (key == "6").then_some(if held.shift { -0.5 } else { 0.5 }),
        },
        "Home" => return reset_point(project, id, env.index_of(first)?),
        _ => return None,
    };
    Some(Edit::Project(action.into()))
}

/// Point `index` of envelope `id` deleted.
pub fn delete_point(project: &ProjectState, id: EnvelopeId, index: usize) -> Option<Edit> {
    let point = *project.automation.get(id)?.point_ids.get(index)?;
    Some(Edit::Project(AutomationAction::DeletePoint { id, point }.into()))
}

/// A lane as the drag under way would leave it: drawn, not written.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub items: Option<automation::AutomationItems>,
    /// The point ids inside a marquee before release.
    pub selection: Option<automation::PointSet>,
    pub envelope: Envelope,
    /// The value under the hand, as the lane says it (`-6.0 dB`).
    pub readout: String,
}

/// Envelope `id` with `edit` done to it, the hand at lane height `lane`.
pub fn draft(project: &ProjectState, id: EnvelopeId, edit: &Edit, lane: f64) -> Option<Draft> {
    let actions = match edit {
        Edit::Project(action) => std::slice::from_ref(action),
        Edit::Together(actions) => actions.as_slice(),
        _ => return None,
    };
    let mut automation = project.automation.clone();
    let mut items = None;
    for action in actions {
        if let project::ProjectAction::AutomationItems(change) = action {
            items = Some(
                items
                    .as_ref()
                    .unwrap_or(&project.automation_items)
                    .apply(&automation, change)
                    .ok()?,
            );
            continue;
        }
        let project::ProjectAction::Automation(action) = action else {
            return None;
        };
        automation = automation.apply(action).ok()?;
    }
    let envelope = automation.get(id)?.clone();
    let readout = said(&envelope.target, value_at_lane(&envelope.target, lane));
    Some(Draft {
        items,
        envelope,
        readout,
        selection: None,
    })
}

/// Who wrote a point, as its lane says it; nothing for somebody's own hand.
pub fn author_said(author: &automation::Author) -> Option<String> {
    match author {
        automation::Author::User => None,
        automation::Author::Plugin(_) => Some("plug-in".to_owned()),
        automation::Author::Leveler => Some("leveler".to_owned()),
        automation::Author::Agent(name) => Some(name.clone()),
        automation::Author::Sections => Some("by section".to_owned()),
    }
}

/// `value` of the parameter at `address`, as its lane says it: a volume in
/// dB, a pan by its side, a mute's state, anything else by its share.
pub fn said(address: &parameters::Address, value: f64) -> String {
    label(address, value, 0)
}

pub(crate) fn precise(address: &parameters::Address, value: f64) -> String {
    label(address, value, 1)
}

fn label(address: &parameters::Address, value: f64, digits: usize) -> String {
    use automation::Target;
    if crate::is_mute(address) {
        return if value > 0.5 { "Muted" } else { "Open" }.into();
    }
    if automation::edits::is_gain(address) {
        if digits > 0 && value > 0.00001 {
            return format!("{:.2} dB", 20.0 * value.log10());
        }
        return format!("{} dB", mixer_view_model::db_label(value));
    }
    match Target::from_address(address) {
        Some(Target::Pan(_) | Target::MasterPan | Target::SendPan(_) | Target::PanPreFx(_)) => {
            let scale = if digits == 0 { 1.0 } else { 10.0 };
            let side = (value * 100.0 * scale).round() / scale;
            match side {
                0.0 => "C".to_owned(),
                side if side < 0.0 => format!("{:.digits$} L", -side),
                side => format!("{side:.digits$} R"),
            }
        }
        _ => format!("{:.digits$} %", lane_value(address, value) * 100.0),
    }
}

/// A point added to envelope `id` at `seconds`, at the value lane height
/// `lane` stands for. Inside a step it steps on, else it's shaped as the
/// envelope's new points are.
pub fn add_point(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let at = time_of(project, envelope, seconds.max(0.0));
    let before = envelope.points.iter().rev().find(|point| point.at <= at);
    let point = Point {
        shape: before
            .map(|point| point.shape)
            .filter(|shape| *shape == Shape::Square)
            .unwrap_or(envelope.default_shape),
        ..Point::new(at, value_at_lane(&envelope.target, lane))
    };
    Some(Edit::Project(AutomationAction::AddPoint { id, point }.into()))
}

/// Point `index` of envelope `id` moved to `seconds` and lane height
/// `lane` (none: its own of either), its shape kept. None when it didn't move.
pub fn move_point(project: &ProjectState, id: EnvelopeId, index: usize, seconds: Option<f64>, lane: Option<f64>) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let old = envelope.points.get(index)?;
    let point = Point {
        at: seconds.map_or(old.at, |seconds| time_of(project, envelope, seconds.max(0.0))),
        value: lane.map_or(old.value, |lane| value_at_lane(&envelope.target, lane)),
        ..*old
    };
    // By its id, so it stays the same point whoever else edits the lane.
    let moved = *envelope.point_ids.get(index)?;
    (point != *old).then(|| {
        Edit::Project(
            AutomationAction::MovePoint {
                id,
                point: moved,
                to: point,
            }
            .into(),
        )
    })
}

/// Toggle just one parameter on each selected track, leaving other lanes alone.
pub fn toggle(project: &ProjectState, tracks: &[track::TrackId], pan: bool, shown: bool) -> Vec<project::ProjectAction> {
    use automation::{Envelope, Target};
    let envelopes = project.automation.envelopes();
    let mut fresh = crate::commands::fresh_ids(envelopes.iter().map(|e| e.id.0));
    tracks
        .iter()
        .map(|&track| {
            let target = if pan { Target::Pan(track) } else { Target::Volume(track) };
            let address: parameters::Address = target.clone().into();
            let action = if let Some(e) = envelopes.iter().find(|e| e.target == address) {
                AutomationAction::ShowEnvelope {
                    id: e.id,
                    visible: !shown || !e.visible,
                }
            } else {
                let mut envelope = Envelope::new(EnvelopeId(fresh()), target);
                envelope.visible = true;
                AutomationAction::AddEnvelope { envelope }
            };
            project::ProjectAction::Automation(action)
        })
        .collect()
}

/// Reveal a control without changing the arm state of an existing lane. One
/// with none gets one, armed where a hand on it is written; where it isn't
/// (`unwritten`, [`ProjectState::unwritten`]) the lane is only to draw on,
/// and none where no curve would play.
pub fn reveal(project: &ProjectState, address: parameters::Address, unwritten: Option<Unwritten>) -> Option<AutomationAction> {
    if let Some(env) = project.automation.on(&address) {
        return (!env.visible).then_some(AutomationAction::ShowEnvelope { id: env.id, visible: true });
    }
    let mut fresh = crate::commands::fresh_ids(project.automation.envelopes().iter().map(|env| env.id.0));
    let new_id = EnvelopeId(fresh());
    match unwritten {
        None => Some(AutomationAction::Automate { address, new_id }),
        Some(Unwritten::SetOnly) => {
            let mut envelope = Envelope::new(new_id, address);
            envelope.visible = true;
            Some(AutomationAction::AddEnvelope { envelope })
        }
        Some(Unwritten::InChain | Unwritten::Locked) => None,
    }
}

/// Whether `action` brings a lane up: the arrangement's lanes come with it.
#[must_use]
pub fn shows_a_lane(action: &AutomationAction) -> bool {
    match action {
        AutomationAction::ShowEnvelope { visible, .. } => *visible,
        AutomationAction::AddEnvelope { envelope } => envelope.visible,
        AutomationAction::Automate { .. } => true,
        _ => false,
    }
}

/// The envelope button on `track`'s panel: its volume and pan lanes
/// shown (each made where it has none, armed, so a ride is written), one step; both showing, every lane
/// of the track's put away.
pub fn show_envelopes(project: &ProjectState, track: track::TrackId) -> Option<Edit> {
    use automation::{Envelope, Target};
    let mut next = project
        .automation
        .envelopes()
        .iter()
        .map(|envelope| envelope.id.0)
        .max()
        .unwrap_or(0);
    let mut actions = Vec::new();
    for target in [Target::Volume(track), Target::Pan(track)] {
        let address: parameters::Address = target.clone().into();
        match project.automation.envelopes().iter().find(|envelope| envelope.target == address) {
            Some(envelope) if envelope.visible => {}
            Some(envelope) => actions.push(project::ProjectAction::Automation(AutomationAction::ShowEnvelope {
                id: envelope.id,
                visible: true,
            })),
            None => {
                next += 1;
                let mut envelope = Envelope::new(EnvelopeId(next), target);
                (envelope.visible, envelope.armed) = (true, true);
                actions.push(project::ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
            }
        }
    }
    if actions.is_empty() {
        let shown = project
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| envelope.visible && lane_track(project, envelope) == Some(track.into()));
        actions.extend(shown.map(|envelope| {
            project::ProjectAction::Automation(AutomationAction::ShowEnvelope {
                id: envelope.id,
                visible: false,
            })
        }));
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// Ctrl+Shift+drag from empty space on envelope `id`'s lane from `from` to `to` (each seconds and
/// lane height): a line drawn, a point where it starts and where it ends in
/// place of what was between, one step. None for no line.
pub fn draw_line(project: &ProjectState, id: EnvelopeId, from: (f64, f64), to: (f64, f64)) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let ((a, a_lane), (b, b_lane)) = if from.0 <= to.0 { (from, to) } else { (to, from) };
    if b - a <= 0.0 {
        return None;
    }
    let point = |at: f64, lane: f64| Point::new(time_of(project, envelope, at.max(0.0)), value_at_lane(&envelope.target, lane));
    let mut points = vec![point(a, a_lane), point(b, b_lane)];
    // Ended inside a step, the lane holds from there on.
    let within = envelope.points.iter().rev().find(|point| point.at <= points[1].at);
    if within.is_some_and(|point| point.shape == Shape::Square) {
        points[1].shape = Shape::Square;
    }
    Some(Edit::Project(AutomationAction::WritePoints { id, points }.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{Envelope, Target};
    use project::ProjectAction;
    use track::{Track, TrackId};

    fn with_pan() -> ProjectState {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        let mut envelope = Envelope::new(EnvelopeId(7), Target::Pan(TrackId(1)));
        envelope.points = vec![Point::new(1.0, 0.0), Point::new(3.0, 0.5)];
        song.apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
            .expect("an envelope")
    }

    #[test]
    fn the_envelope_button_shows_volume_and_pan_and_a_ctrl_drag_draws_a_line() {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        let Some(Edit::Together(made)) = show_envelopes(&song, TrackId(1)) else {
            panic!("made")
        };
        let shown = song.apply_all(&made).unwrap();
        assert_eq!(shown.automation.envelopes().iter().filter(|envelope| envelope.visible).count(), 2);
        let Some(Edit::Together(hidden)) = show_envelopes(&shown, TrackId(1)) else {
            panic!("both show already: put away")
        };
        assert!(
            shown
                .apply_all(&hidden)
                .unwrap()
                .automation
                .envelopes()
                .iter()
                .all(|envelope| !envelope.visible)
        );
        let volume = shown.automation.envelopes()[0].id;
        let between = add_point(&shown, volume, 3.0, 0.5).expect("a point between");
        let Edit::Project(between) = between else { panic!("one action") };
        let shown = shown.apply(&between).unwrap();
        let Some(Edit::Project(drawn)) = draw_line(&shown, volume, (4.0, 0.2), (2.0, 0.8)) else {
            panic!("a line")
        };
        let after = shown.apply(&drawn).unwrap();
        let points: Vec<f64> = after.automation.get(volume).unwrap().points.iter().map(|point| point.at).collect();
        assert_eq!(
            points,
            [2.0, 4.0],
            "in time order whichever way it was drawn, in place of what was between"
        );
    }

    #[test]
    fn a_selection_tilts_and_pastes_to_master_pan_but_not_volume() {
        let mut song = with_pan();
        for (id, target) in [(8, Target::MasterPan), (9, Target::MasterVolume)] {
            let mut envelope = Envelope::new(EnvelopeId(id), target);
            envelope.visible = true;
            song = song
                .apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
                .unwrap();
        }
        let pan = song.automation.get(EnvelopeId(7)).unwrap();
        let set = automation::PointSet {
            envelope: pan.id,
            ids: pan.point_ids.clone(),
        };
        let Edit::Project(tilt) = key(
            &song,
            &set,
            "ArrowUp",
            tool::Held {
                alt: true,
                ..Default::default()
            },
        )
        .unwrap() else {
            panic!()
        };
        let tilted = song.apply(&tilt).unwrap();
        let lane = tilted.automation.get(pan.id).unwrap();
        assert_eq!(lane.points[0].value, 0.);
        assert!((lane.points[1].value - 0.51).abs() < 1e-9);
        let clip = Copied::of(&tilted, &set).unwrap();
        assert!(clip.paste_into(&song, EnvelopeId(9), 5.).is_none());
        let paste = clip.paste_into(&song, EnvelopeId(8), 5.).unwrap();
        let after = song.apply(&ProjectAction::Automation(paste)).unwrap();
        let master = after.automation.get(EnvelopeId(8)).unwrap();
        assert_eq!(lane_track(&after, master), Some(mixer::StripId::MASTER));
        assert_eq!(master.value_at(7.), Some(lane.points[1].value));
    }

    #[test]
    fn a_point_near_the_pointer_is_found_and_one_far_is_not() {
        let song = with_pan();
        // Pan's lane: -1 at the foot, 1 at the top; 0 is half way. 100 px a second, a 60 px lane.
        assert_eq!(point_at(&song, EnvelopeId(7), 1.02, 0.5, 100.0, 60.0), Some(0));
        assert_eq!(point_at(&song, EnvelopeId(7), 3.0, 0.75, 100.0, 60.0), Some(1));
        assert_eq!(point_at(&song, EnvelopeId(7), 2.0, 0.5, 100.0, 60.0), None);
    }

    #[test]
    fn a_draft_is_the_lane_as_the_drag_would_leave_it() {
        let song = with_pan();
        assert!(on_curve(&song, EnvelopeId(7), 2.0, 0.625, 60.0), "half way between the points");
        assert!(!on_curve(&song, EnvelopeId(7), 2.0, 0.2, 60.0));
        let moved = move_point(&song, EnvelopeId(7), 1, Some(4.0), Some(0.25)).expect("moved");
        let draft = draft(&song, EnvelopeId(7), &moved, 0.25).expect("a draft");
        assert_eq!(draft.readout, "50 L");
        assert_eq!(draft.envelope.points[1].at, 4.0);
        assert_eq!(song.automation.get(EnvelopeId(7)).unwrap().points[1].at, 3.0, "nothing written");
        let gone = delete_point(&song, EnvelopeId(7), 0).expect("deleted");
        assert_eq!(super::draft(&song, EnvelopeId(7), &gone, 0.5).unwrap().envelope.points.len(), 1);
    }

    #[test]
    fn a_point_is_added_and_moved_at_the_lanes_scale() {
        let song = with_pan();
        let added = add_point(&song, EnvelopeId(7), 2.0, 1.0).expect("added");
        assert_eq!(
            added,
            Edit::Project(
                AutomationAction::AddPoint {
                    id: EnvelopeId(7),
                    point: Point::new(2.0, 1.0)
                }
                .into()
            ),
            "the top is hard right"
        );
        let moved = move_point(&song, EnvelopeId(7), 1, Some(4.0), Some(0.0)).expect("moved");
        assert_eq!(
            moved,
            Edit::Project(
                AutomationAction::MovePoint {
                    id: EnvelopeId(7),
                    point: automation::PointId(2),
                    to: Point::new(4.0, -1.0)
                }
                .into()
            )
        );
        assert_eq!(move_point(&song, EnvelopeId(7), 1, Some(3.0), Some(0.75)), None, "where it was");
        assert_eq!(move_point(&song, EnvelopeId(7), 1, None, None), None, "moved no way");
    }

    #[test]
    fn a_point_put_inside_a_step_steps_on() {
        let mut song = with_pan();
        let mut stepped = song.automation.get(EnvelopeId(7)).unwrap().clone();
        for point in &mut stepped.points {
            point.shape = Shape::Square;
        }
        song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        song = song.apply(&AutomationAction::AddEnvelope { envelope: stepped }.into()).unwrap();
        let Some(Edit::Project(added)) = add_point(&song, EnvelopeId(7), 2.0, 1.0) else {
            panic!("added")
        };
        let after = song.apply(&added).unwrap();
        let points = &after.automation.get(EnvelopeId(7)).unwrap().points;
        assert_eq!((points[1].at, points[1].shape), (2.0, Shape::Square));
    }
}

/// A pencil leaves one value per time. Going back over the same place
/// replaces just that part of the stroke.
#[derive(Default)]
pub(crate) struct Stroke {
    path: Vec<(f64, f64)>,
    last: Option<(f64, f64)>,
}

impl Stroke {
    pub(crate) fn draw(
        &mut self,
        project: &ProjectState,
        id: EnvelopeId,
        from: (f64, f64),
        to: (f64, f64),
        snap: crate::snapping::Snapping,
    ) -> Option<Edit> {
        let env = project.automation.get(id)?;
        let now = (snap.time(to.0), to.1);
        let last = self.last.replace(now).unwrap_or((snap.time(from.0), from.1));
        if self.path.is_empty() {
            self.path.push(last);
        }
        let (a, b) = if last.0 <= now.0 { (last, now) } else { (now, last) };
        let start = self.path.partition_point(|p| p.0 < a.0);
        let end = self.path.partition_point(|p| p.0 <= b.0);
        if a.0 == b.0 {
            self.path.splice(start..end, [now]);
        } else {
            let count = snap.step.map_or(1, |step| ((b.0 - a.0) / step).round().clamp(1., 65536.) as usize);
            self.path.splice(
                start..end,
                (0..=count).map(|i| {
                    if i == count {
                        return b;
                    }
                    let t = i as f64 / count as f64;
                    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
                }),
            );
        }
        if self.path.len() < 2 {
            return None;
        }
        let mut points: Vec<_> = self
            .path
            .iter()
            .map(|&(seconds, height)| Point::new(time_of(project, env, seconds), value_at_lane(&env.target, height)))
            .collect();
        if let Some(last) = points.last_mut()
            && env
                .points
                .iter()
                .rev()
                .find(|p| p.at <= last.at)
                .is_some_and(|p| p.shape == Shape::Square)
        {
            last.shape = Shape::Square;
        }
        let tolerance = snap.step.is_none().then(|| automation::stretch::fine(env));
        let action = automation_lane::gesture::pencil_values(env, points, tolerance)?;
        Some(Edit::Project(action.into()))
    }
}
