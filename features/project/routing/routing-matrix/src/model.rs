//! The matrix as plain values: the tracks down the side, where sound goes
//! across the top, and what stands where they meet ([`matrix`]), and what a
//! press on a cell does ([`press`]), a drag of a send's level ([`level`])
//! and which cells a window of it shows ([`Window`]). Nothing here is drawn.

use actions::Action;
use mixer::StripId;
use mixer_view_model::Edit;
use mixer_view_model::sends::{self, SendRow};
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, SendId};
use track::TrackId;

/// A row's track, or a column's: where sound comes from, where it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Head<T = StripId> {
    pub id: T,
    pub name: String,
    /// `0xRRGGBB`, or none.
    pub colour: Option<u32>,
    /// How deep in folders it is.
    pub depth: u32,
}

/// A hardware pair has its own identity even when a device is offline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum To {
    Strip(StripId),
    Hardware(routing::Channels),
}

impl To {
    pub fn key(self) -> String {
        match self {
            Self::Strip(id) => key_of(id),
            Self::Hardware(outputs) => format!("out-{}-{}", outputs.start + 1, outputs.start + outputs.count),
        }
    }

    pub fn cell(self, project: &ProjectState, from: StripId) -> Cell {
        let outputs = match self {
            Self::Strip(to) => return cell(project, from, to),
            Self::Hardware(outputs) => outputs,
        };
        let StripId::Track(track) = from else { return Cell::Nothing };
        let mut sends = project
            .routing
            .sends_from(track)
            .filter(|s| s.to == routing::Destination::Hardware { outputs });
        match (sends.next(), sends.count()) {
            (Some(s), 0) => sends::row_of(project, s.id).map_or(Cell::Nothing, Cell::Send),
            (Some(_), n) => Cell::Several(n + 1),
            _ => Cell::Open,
        }
    }

    pub fn press(self, project: &ProjectState, from: StripId) -> Press {
        let StripId::Track(track) = from else { return Press::Nothing };
        match self {
            Self::Strip(to) => press(project, from, to),
            Self::Hardware(outputs) => match self.cell(project, from) {
                Cell::Open => Press::Do(
                    RoutingAction::AddSend {
                        send: routing::Send::new(project.next_send(), track, routing::Destination::Hardware { outputs }).beside(),
                    }
                    .into(),
                ),
                Cell::Send(send) => Press::Open(send.id),
                Cell::Several(_) => Press::List(track),
                _ => Press::Nothing,
            },
        }
    }
}

/// What stands where a row's track meets a column's.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// The track itself, or a master it only reaches through its folder.
    Nothing,
    /// Its folder (the master, for a track in none), and whether it goes there.
    Parent { on: bool },
    /// One send, as its strip lists it: its level, or none for MIDI alone.
    Send(SendRow),
    /// More than one, which a cell can't tell apart: its strip's list does.
    Several(usize),
    /// Nowhere yet: a press sends there.
    Open,
    /// A send there would feed back.
    FeedsBack,
}

/// The rows and the columns. What stands where they meet is worked out for
/// the cells on screen alone ([`cell`]): a big session has tens of thousands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Matrix {
    pub rows: Vec<Head>,
    pub columns: Vec<Head<To>>,
}

/// The matrix of `project`: a row for every track whose name holds
/// `filter`, a column for the master and every track something goes to (a
/// folder, a bus), or for every track with `all`, to send somewhere new.
#[must_use]
pub fn matrix(project: &ProjectState, filter: &str, all: bool) -> Matrix {
    let strips = mixer_view_model::strips(project, None);
    let head = |strip: &mixer_view_model::Strip| Head {
        id: strip.id,
        name: strip.name.clone(),
        colour: strip.color,
        depth: strip.depth,
    };
    let wanted = filter.trim().to_lowercase();
    let rows: Vec<Head> = strips
        .iter()
        .filter(|strip| strip.name.to_lowercase().contains(&wanted))
        .map(head)
        .collect();
    let master = Head {
        id: StripId::MASTER,
        name: "Master".to_owned(),
        colour: None,
        depth: 0,
    };
    let taking = strips
        .iter()
        .filter(|strip| all || strip.is_folder || strip.receive_count > 0)
        .map(head);
    let mut columns: Vec<_> = std::iter::once(master)
        .chain(taking)
        .map(|h| Head {
            id: To::Strip(h.id),
            name: h.name,
            colour: h.colour,
            depth: h.depth,
        })
        .collect();
    // The project can be routed away from its device. Show every standard
    // stereo pair and mono output, plus any other mapped channel range.
    let mut outputs: Vec<_> = project
        .routing
        .sends()
        .iter()
        .filter_map(|s| match s.to {
            routing::Destination::Hardware { outputs } => Some(outputs),
            _ => None,
        })
        .collect();
    for count in [2, 1] {
        outputs.extend(
            (0..routing::MAX_CHANNELS)
                .step_by(count as usize)
                .map(|start| routing::Channels { start, count }),
        );
    }
    outputs.sort_unstable_by_key(|o| (std::cmp::Reverse(o.count), o.start));
    outputs.dedup();
    columns.extend(outputs.into_iter().map(|o| Head {
        id: To::Hardware(o),
        name: format!("Out {}", sends::channels(o)),
        colour: None,
        depth: 0,
    }));
    Matrix { rows, columns }
}

/// What stands where `from` meets `to`.
#[must_use]
pub fn cell(project: &ProjectState, from: StripId, to: StripId) -> Cell {
    let StripId::Track(from) = from else { return Cell::Nothing };
    let folder = project.tracks.get(from).and_then(|track| track.parent);
    let on = project.routing.parent_send(from);
    let StripId::Track(to) = to else {
        return if folder.is_none() { Cell::Parent { on } } else { Cell::Nothing };
    };
    if from == to {
        return Cell::Nothing;
    }
    let mut there = project.routing.sends_from(from).filter(|send| send.to_track_id() == Some(to));
    // The routing's rule: refused where the one sent to already reaches it.
    let feeds_back = || project.routing.feeds(&project.tracks, to, from);
    let inside = folder == Some(to);
    match (there.next(), there.count()) {
        // It goes there as one of the folder's, and by sends of its own.
        (Some(_), more) if inside && on => Cell::Several(more + 2),
        (None, _) if inside && on => Cell::Parent { on },
        (Some(send), 0) => sends::row_of(project, send.id).map_or(Cell::Nothing, Cell::Send),
        (Some(_), more) => Cell::Several(more + 1),
        (None, _) if feeds_back() => Cell::FeedsBack,
        (None, _) if inside => Cell::Parent { on },
        (None, _) => Cell::Open,
    }
}

/// A send's edit as the named action it is.
#[must_use]
pub fn action(edit: Edit) -> Option<Action> {
    match edit {
        Edit::Project(ProjectAction::Routing(action)) => Some(action.into()),
        Edit::Project(_) | Edit::Together(_) | Edit::Timeline(_) | Edit::Preset(_) => None,
    }
}

/// A list's edit as the named actions it is: a send's own, or a send taken
/// off with what it keyed let go of.
#[must_use]
pub fn actions(edit: Edit) -> Vec<Action> {
    let named = |action| match action {
        ProjectAction::Routing(action) => Some(action.into()),
        ProjectAction::Effects(action) => Some(action.into()),
        _ => None,
    };
    match edit {
        Edit::Project(action) => named(action).into_iter().collect(),
        Edit::Together(all) => all.into_iter().filter_map(named).collect(),
        Edit::Timeline(_) | Edit::Preset(_) => Vec::new(),
    }
}

/// What a press on a cell does.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// One action, now: a send made, a folder switched.
    Do(Action),
    /// The send there opened, to change or take off.
    Open(SendId),
    /// This track's sends listed: more than one of them is there.
    List(TrackId),
    /// Nothing can go there.
    Nothing,
}

/// What a press where `from` meets `to` does.
#[must_use]
pub fn press(project: &ProjectState, from: StripId, to: StripId) -> Press {
    let StripId::Track(track) = from else { return Press::Nothing };
    match (cell(project, from, to), to) {
        (Cell::Parent { on }, _) => Press::Do(RoutingAction::SetParentSend { track, on: !on }.into()),
        (Cell::Send(send), _) => Press::Open(send.id),
        (Cell::Open, StripId::Track(to)) => action(sends::add(project, track, to)).map_or(Press::Nothing, Press::Do),
        (Cell::Several(_), _) => Press::List(track),
        (Cell::Open | Cell::Nothing | Cell::FeedsBack, _) => Press::Nothing,
    }
}

/// What a cell says when the pointer rests on it.
#[must_use]
pub fn says(cell: &Cell, from: &str, to: &str) -> String {
    match cell {
        Cell::Nothing => String::new(),
        Cell::Parent { on: true } => format!("{from} goes to {to}"),
        Cell::Parent { on: false } => format!("{from} doesn't go to {to}: press to send it there"),
        Cell::Send(send) => {
            let onto = send
                .onto
                .map(|onto| format!(", onto its channels {}{}", sends::channels(onto), send.listener_label()))
                .unwrap_or_default();
            let muted = if send.muted { ", muted" } else { "" };
            if send.audio {
                let level = mixer_view_model::db_label(send.gain);
                format!("{from} sends to {to} at {level} dB{onto}{muted}: press to change it")
            } else {
                format!("{from} sends its MIDI to {to}{muted}: press to change it")
            }
        }
        Cell::Several(count) => format!("{from} goes to {to} {count} ways: press to list its sends"),
        Cell::Open => format!("Press to send {from} to {to}"),
        Cell::FeedsBack => format!("{to} already reaches {from}: a send there would feed back"),
    }
}

/// `track`'s id as a script finds its row or column (`1`, `master`).
#[must_use]
pub fn key_of(id: StripId) -> String {
    match id {
        StripId::Track(TrackId(track)) => track.to_string(),
        StripId::Master(_) => "master".to_owned(),
    }
}

/// How far a send's level is dragged for the whole of a fader's travel,
/// pixels; with Shift held, ten times as far.
const TRAVEL: f64 = 200.0;

/// The gain a send at `gain` is dragged to by a pointer `up` pixels above
/// where it was pressed, along the fader's taper.
#[must_use]
pub fn level(gain: f64, up: f64, fine: bool) -> f64 {
    use mixer_view_model::fader;
    if up == 0.0 {
        return gain;
    }
    let travel = if fine { TRAVEL * 10.0 } else { TRAVEL };
    fader::gain(fader::position(gain) + up / travel).min(routing::MAX_GAIN)
}

/// A send's level a step louder (`up`) or quieter: one decibel, a tenth of
/// one with `fine`.
#[must_use]
pub fn nudged(gain: f64, up: bool, fine: bool) -> f64 {
    let db = if fine { 0.1 } else { 1.0 } * if up { 1.0 } else { -1.0 };
    // From silence, up to where a fader first reads a level.
    if gain <= 0.0 && up {
        0.001
    } else {
        (gain * 10_f64.powf(db / 20.0)).min(routing::MAX_GAIN)
    }
}

/// The part of the matrix on screen: how far it's scrolled, and its room,
/// pixels, of cells this wide and tall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub at: (f64, f64),
    pub room: (f64, f64),
    pub cell: (f64, f64),
}

impl Window {
    /// The columns and the rows of `matrix` any part of which is shown.
    #[must_use]
    pub fn shown(&self, matrix: &Matrix) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let along = |at: f64, room: f64, each: f64, count: usize| {
            let (from, to) = ((at / each).floor().max(0.0) as usize, ((at + room) / each).ceil().max(0.0) as usize);
            from.min(count)..to.min(count)
        };
        (
            along(self.at.0, self.room.0, self.cell.0, matrix.columns.len()),
            along(self.at.1, self.room.1, self.cell.1, matrix.rows.len()),
        )
    }

    /// Scrolled by this much, no further than the matrix goes.
    #[must_use]
    pub fn scrolled(self, by: (f64, f64), matrix: &Matrix) -> Window {
        let along = |at: f64, by: f64, room: f64, each: f64, count: usize| (at + by).min(each * count as f64 - room).max(0.0);
        let x = along(self.at.0, by.0, self.room.0, self.cell.0, matrix.columns.len());
        let y = along(self.at.1, by.1, self.room.1, self.cell.1, matrix.rows.len());
        Window { at: (x, y), ..self }
    }

    /// Scrolled just far enough that the cell at `column`, `row` is whole.
    #[must_use]
    pub fn showing(self, (column, row): (usize, usize)) -> Window {
        let along = |at: f64, room: f64, each: f64, n: usize| at.min(each * n as f64).max(each * (n + 1) as f64 - room).max(0.0);
        let at = (
            along(self.at.0, self.room.0, self.cell.0, column),
            along(self.at.1, self.room.1, self.cell.1, row),
        );
        Window { at, ..self }
    }
}
