//! The matrix as plain values: the tracks down the side, where sound goes
//! across the top, and what stands where they meet ([`matrix`]), and what a
//! press on a cell does ([`press`]). Nothing here is drawn.

use actions::Action;
use mixer::StripId;
use mixer_view_model::Edit;
use mixer_view_model::sends::{self, SendRow};
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, SendId};
use track::TrackId;

/// A row's track, or a column's: where sound comes from, where it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub id: StripId,
    pub name: String,
    /// `0xRRGGBB`, or none.
    pub colour: Option<u32>,
    /// How deep in folders it is.
    pub depth: u32,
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

/// The rows, the columns, and a row of cells for each row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Matrix {
    pub rows: Vec<Head>,
    pub columns: Vec<Head>,
    pub cells: Vec<Vec<Cell>>,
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
    let columns: Vec<Head> = std::iter::once(master).chain(taking).collect();
    let cells = rows
        .iter()
        .map(|row| columns.iter().map(|column| cell(project, row.id, column.id)).collect())
        .collect();
    Matrix { rows, columns, cells }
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
    if folder == Some(to) && on {
        return Cell::Parent { on };
    }
    let mut there = project.routing.sends_from(from).filter(|send| send.to_track_id() == Some(to));
    match (there.next(), there.count()) {
        (Some(send), 0) => sends::row_of(project, send.id).map_or(Cell::Nothing, Cell::Send),
        (Some(_), more) => Cell::Several(more + 1),
        (None, _) if folder == Some(to) => Cell::Parent { on },
        // The routing's rule: refused where the one sent to already reaches it.
        (None, _) if project.routing.feeds(&project.tracks, to, from) => Cell::FeedsBack,
        (None, _) => Cell::Open,
    }
}

/// A send's edit as the named action it is.
#[must_use]
pub fn action(edit: Edit) -> Option<Action> {
    match edit {
        Edit::Project(ProjectAction::Routing(action)) => Some(action.into()),
        Edit::Project(_) | Edit::Timeline(_) => None,
    }
}

/// What a press on a cell does.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// One action, now: a send made, a folder switched.
    Do(Action),
    /// The send there opened, to change or take off.
    Open(SendId),
    /// Nothing can go there, or more than one send does.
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
        (Cell::Open | Cell::Nothing | Cell::Several(_) | Cell::FeedsBack, _) => Press::Nothing,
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
                .map(|onto| format!(", onto its channels {}", sends::channels(onto)))
                .unwrap_or_default();
            let muted = if send.muted { ", muted" } else { "" };
            if send.audio {
                let level = mixer_view_model::db_label(send.gain);
                format!("{from} sends to {to} at {level} dB{onto}{muted}: press to change it")
            } else {
                format!("{from} sends its MIDI to {to}{muted}: press to change it")
            }
        }
        Cell::Several(count) => format!("{from} has {count} sends to {to}: its strip's sends list them"),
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
