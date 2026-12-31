//! What the Marker Manager shows and what each gesture sends, as plain
//! values: a row per mark ([`rows`]), the rows a filter keeps
//! ([`filtered`]), and the actions a press, a place typed, a kind picked and
//! a lane named ask for.

use actions::Action;
use marker::roles::{SECTIONS_LANE, SONG_LANE};
use marker::{MarkId, MarkerAction, Marks, Role};
use project::{ProjectAction, ProjectState};
use tempo_map::{BarPosition, TempoMap};
use timeline::{Pick, TimelineAction};
use timeline_view_model::Edit;
use timeline_view_model::song_lanes::{bar_at, kinds};
use transport::TransportAction;

/// What a mark is to the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Marker,
    Role(Role),
    Region,
    Section,
    Song,
}

impl Kind {
    /// What a marker can be, and what a region can.
    pub const MARKERS: [Kind; 4] = [
        Kind::Marker,
        Kind::Role(Role::CountIn),
        Kind::Role(Role::SongStart),
        Kind::Role(Role::SongEnd),
    ];
    pub const REGIONS: [Kind; 3] = [Kind::Region, Kind::Section, Kind::Song];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Kind::Marker => "Marker",
            Kind::Role(role) => role.label(),
            Kind::Region => "Region",
            Kind::Section => "Section",
            Kind::Song => "Song",
        }
    }

    /// Those a mark of this kind can be instead.
    #[must_use]
    pub fn others(self) -> &'static [Kind] {
        match self {
            Kind::Marker | Kind::Role(_) => &Self::MARKERS,
            Kind::Region | Kind::Section | Kind::Song => &Self::REGIONS,
        }
    }
}

/// Which marks are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Which {
    #[default]
    All,
    Markers,
    Regions,
    Sections,
}

impl Which {
    pub const ALL: [Which; 4] = [Which::All, Which::Markers, Which::Regions, Which::Sections];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Which::All => "All",
            Which::Markers => "Markers",
            Which::Regions => "Regions",
            Which::Sections => "Sections",
        }
    }

    fn keeps(self, kind: Kind) -> bool {
        match self {
            Which::All => true,
            Which::Markers => matches!(kind, Kind::Marker | Kind::Role(_)),
            Which::Regions => matches!(kind, Kind::Region | Kind::Section | Kind::Song),
            Which::Sections => kind == Kind::Section,
        }
    }
}

/// One mark, as a row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: MarkId,
    pub kind: Kind,
    /// Its label: empty for a marker that's the song's start or end, which
    /// its kind says.
    pub name: String,
    pub number: Option<u32>,
    /// `0xRRGGBB`, or none (the ruler's).
    pub colour: Option<u32>,
    pub start: f64,
    /// A region's.
    pub end: Option<f64>,
    pub lane: u32,
    /// Its lane, by name.
    pub lane_name: String,
    pub selected: bool,
}

/// What a lane is called: its name, or its number.
#[must_use]
pub fn lane_name(marks: &Marks, lane: u32) -> String {
    marks
        .lanes()
        .get(lane as usize)
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Lane {}", lane + 1), Clone::clone)
}

/// Every mark, by time, the ones in `selected` marked.
#[must_use]
pub fn rows(marks: &Marks, selected: &[MarkId]) -> Vec<Row> {
    let sections: Vec<MarkId> = marks.sections().map(|section| section.id).collect();
    let markers = marks.markers().iter().map(|marker| {
        let role = Role::of(&marker.name);
        Row {
            id: marker.id,
            kind: role.map_or(Kind::Marker, Kind::Role),
            name: if role.is_some() { String::new() } else { marker.name.clone() },
            number: marker.number,
            colour: marker.color,
            start: marker.at,
            end: None,
            lane: marker.lane.unwrap_or(0),
            lane_name: lane_name(marks, marker.lane.unwrap_or(0)),
            selected: selected.contains(&marker.id),
        }
    });
    let regions = marks.regions().iter().map(|region| Row {
        id: region.id,
        kind: if sections.contains(&region.id) {
            Kind::Section
        } else if region.lane == Some(SONG_LANE) {
            Kind::Song
        } else {
            Kind::Region
        },
        name: region.name.clone(),
        number: region.number,
        colour: region.color,
        start: region.start,
        end: Some(region.end),
        lane: region.lane.unwrap_or(0),
        lane_name: lane_name(marks, region.lane.unwrap_or(0)),
        selected: selected.contains(&region.id),
    });
    let mut rows: Vec<Row> = regions.chain(markers).collect();
    // The song before its first section before the marker at its start.
    rows.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then(b.end.unwrap_or(0.0).total_cmp(&a.end.unwrap_or(0.0)))
    });
    rows
}

/// The rows `which` lists that have every word of `words` in their name,
/// kind, lane or number.
#[must_use]
pub fn filtered(rows: &[Row], words: &str, which: Which) -> Vec<Row> {
    let found = |row: &&Row| {
        let number = row.number.map(|number| number.to_string()).unwrap_or_default();
        window_parts::matches(words, &[&row.name, row.kind.label(), &row.lane_name, &number])
    };
    rows.iter().filter(|row| which.keeps(row.kind)).filter(found).cloned().collect()
}

/// Where `seconds` is, as `bar.beat`, with the hundredths of the beat when
/// it's on none.
#[must_use]
pub fn place(tempo: &TempoMap, seconds: f64) -> String {
    // A place on a line may be a hair before it.
    let (bar, beat, fraction) = bar_at(tempo, seconds + 1e-6);
    match (fraction * 100.0).round() as u32 {
        0 => format!("{bar}.{beat}"),
        sub => format!("{bar}.{beat}.{:02}", sub.min(99)),
    }
}

/// `seconds` as `m:ss.mmm`.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let thousandths = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", thousandths / 60_000, thousandths / 1000 % 60, thousandths % 1000)
}

/// The place typed as `12`, `12.3`, `12.3.50` (a bar, its beat, hundredths
/// of it), `1:23.5` or `83.5s`: seconds, or none for anything else.
#[must_use]
pub fn placed(tempo: &TempoMap, typed: &str) -> Option<f64> {
    let typed = typed.trim();
    let seconds = |text: &str| text.trim().parse::<f64>().ok().filter(|at| at.is_finite() && *at >= 0.0);
    if let Some(text) = typed.strip_suffix('s') {
        return seconds(text);
    }
    if let Some((minutes, rest)) = typed.split_once(':') {
        return Some(f64::from(minutes.trim().parse::<u32>().ok()?) * 60.0 + seconds(rest).filter(|rest| *rest < 60.0)?);
    }
    let mut parts = typed
        .split('.')
        .map(|part| part.trim().parse::<i32>().ok().filter(|part| *part >= 0));
    let bar = parts.next()??.max(1);
    let beat = parts.next().unwrap_or(Some(1))?.max(1);
    let sub = parts.next().unwrap_or(Some(0))?.min(99);
    if parts.next().is_some() {
        return None;
    }
    let position = BarPosition {
        bar,
        beat,
        fraction: f64::from(sub) / 100.0,
    };
    Some(tempo.seconds_at_bar(position).0.max(0.0))
}

/// How a press on a row picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Only,
    Toggle,
    /// Everything from the last one pressed.
    Range,
}

/// A press on `id`, picking from `anchor` over the rows listed now
/// (`shown`): the selection it sends, and the anchor after it.
#[must_use]
pub fn press(id: MarkId, how: Press, anchor: Option<MarkId>, shown: &[MarkId]) -> (Action, MarkId) {
    let at = |id| shown.iter().position(|each| *each == id);
    let (marks, how, anchor) = match (how, anchor.and_then(at), at(id)) {
        (Press::Range, Some(from), Some(to)) => (shown[from.min(to)..=from.max(to)].to_vec(), Pick::Only, shown[from]),
        (Press::Toggle, ..) => (vec![id], Pick::Toggle, id),
        _ => (vec![id], Pick::Only, id),
    };
    (TimelineAction::SelectMarks { marks, how }.into(), anchor)
}

/// Go to `row`: the edit cursor and the song there, and a region the time
/// selection too.
#[must_use]
pub fn gone_to(row: &Row) -> Vec<Action> {
    let mut actions: Vec<Action> = vec![
        TimelineAction::SetEditCursor { at: row.start.max(0.0) }.into(),
        TransportAction::Seek {
            seconds: row.start.max(0.0),
        }
        .into(),
    ];
    if let Some(end) = row.end {
        let range = Some(timeline::Range { start: row.start, end });
        actions.push(TimelineAction::SetTimeSelection { range }.into());
    }
    actions
}

/// A change to every mark of `rows`: `marker` for its markers, `region` for
/// its regions.
fn each(rows: &[Row], marker: impl Fn(&Row) -> MarkerAction, region: impl Fn(&Row) -> MarkerAction) -> Vec<Action> {
    rows.iter()
        .map(|row| if row.end.is_some() { region(row) } else { marker(row) })
        .map(Action::from)
        .collect()
}

#[must_use]
pub fn removed(rows: &[Row]) -> Vec<Action> {
    each(
        rows,
        |row| MarkerAction::RemoveMarker { id: row.id },
        |row| MarkerAction::RemoveRegion { id: row.id },
    )
}

#[must_use]
pub fn coloured(rows: &[Row], color: Option<u32>) -> Vec<Action> {
    each(
        rows,
        |row| MarkerAction::SetMarkerColor { id: row.id, color },
        |row| MarkerAction::SetRegionColor { id: row.id, color },
    )
}

#[must_use]
pub fn on_lane(rows: &[Row], lane: u32) -> Vec<Action> {
    let lane = Some(lane);
    each(
        rows,
        |row| MarkerAction::SetMarkerLane { id: row.id, lane },
        |row| MarkerAction::SetRegionLane { id: row.id, lane },
    )
}

/// `row` renamed `name`, trimmed: nothing when it's the name it has.
#[must_use]
pub fn renamed(row: &Row, name: &str) -> Vec<Action> {
    let name = name.trim();
    if name == row.name {
        return Vec::new();
    }
    each(
        std::slice::from_ref(row),
        |row| MarkerAction::RenameMarker {
            id: row.id,
            name: name.to_owned(),
        },
        |row| MarkerAction::RenameRegion {
            id: row.id,
            name: name.to_owned(),
        },
    )
}

/// `row` given the number typed, or none for nothing typed.
///
/// # Errors
/// What's typed is no number.
pub fn numbered(row: &Row, typed: &str) -> Result<Vec<Action>, &'static str> {
    let typed = typed.trim();
    let number = if typed.is_empty() {
        None
    } else {
        Some(typed.parse::<u32>().map_err(|_| "Not a number")?)
    };
    if number == row.number {
        return Ok(Vec::new());
    }
    Ok(each(
        std::slice::from_ref(row),
        |row| MarkerAction::SetMarkerNumber { id: row.id, number },
        |row| MarkerAction::SetRegionNumber { id: row.id, number },
    ))
}

/// Which end of a mark is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

/// `row` put where `typed` says: a marker there, a region's start or end.
///
/// # Errors
/// What's typed is no place, or a region would end before it starts.
pub fn moved(tempo: &TempoMap, row: &Row, end: End, typed: &str) -> Result<Vec<Action>, &'static str> {
    let at = placed(tempo, typed).ok_or("Type a bar (12.3) or a time (1:23.5)")?;
    let was = if end == End::Start {
        row.start
    } else {
        row.end.unwrap_or(row.start)
    };
    // Typed back as it's shown: it stays where it is, off the grid or not.
    if typed.trim() == place(tempo, was) {
        return Ok(Vec::new());
    }
    let action = match (row.end, end) {
        (None, _) => MarkerAction::MoveMarker { id: row.id, at },
        (Some(end), End::Start) => MarkerAction::SetRegionBounds {
            id: row.id,
            start: at,
            end,
        },
        (Some(_), End::End) => MarkerAction::SetRegionBounds {
            id: row.id,
            start: row.start,
            end: at,
        },
    };
    if let MarkerAction::SetRegionBounds { start, end, .. } = action
        && start >= end
    {
        return Err("It would end before it starts");
    }
    Ok(vec![action.into()])
}

/// `row` made a `kind`.
///
/// # Errors
/// Why it can't be: the song has one, or a section is there.
pub fn made(marks: &Marks, row: &Row, kind: Kind) -> Result<Vec<Action>, &'static str> {
    let named = match kind {
        _ if kind == row.kind => return Ok(Vec::new()),
        // The role was its name.
        Kind::Marker => {
            return Ok(vec![
                MarkerAction::RenameMarker {
                    id: row.id,
                    name: String::new(),
                }
                .into(),
            ]);
        }
        Kind::Role(role) => role.name(),
        Kind::Region => "Plain",
        Kind::Section => "Sections",
        Kind::Song => "Song",
    };
    kinds::assign(marks, row.id, named).map(actions_of)
}

/// The mark actions `edit` is.
fn actions_of(edit: Edit) -> Vec<Action> {
    let edits = match edit {
        Edit::Project(action) => vec![action],
        Edit::Together(actions) => actions,
        _ => Vec::new(),
    };
    edits
        .into_iter()
        .filter_map(|action| match action {
            ProjectAction::Marker(action) => Some(action.into()),
            _ => None,
        })
        .collect()
}

/// A ruler lane, as the lanes' list has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    pub lane: u32,
    /// Empty for one with no name.
    pub name: String,
    pub marks: usize,
    pub shown: bool,
}

/// The ruler's lanes: every one named or with a mark on it.
#[must_use]
pub fn lanes(marks: &Marks, hidden: &[u32]) -> Vec<Lane> {
    let on = |lane: u32| {
        let markers = marks.markers().iter().filter(|marker| marker.lane.unwrap_or(0) == lane).count();
        markers + marks.regions().iter().filter(|region| region.lane.unwrap_or(0) == lane).count()
    };
    let used = marks
        .markers()
        .iter()
        .map(|marker| marker.lane)
        .chain(marks.regions().iter().map(|region| region.lane))
        .map(|lane| lane.unwrap_or(0) + 1)
        .max()
        .unwrap_or(1);
    let many = used.max(u32::try_from(marks.lanes().len()).unwrap_or(0));
    (0..many)
        .map(|lane| Lane {
            lane,
            name: marks.lanes().get(lane as usize).cloned().unwrap_or_default(),
            marks: on(lane),
            shown: !hidden.contains(&lane),
        })
        .collect()
}

/// A lane after the last, called by its number until it's named. The song's
/// three come first.
#[must_use]
pub fn another_lane(marks: &Marks) -> Action {
    let after = lanes(marks, &[]).len().max(marker::roles::LANE_NAMES.len());
    let lane = u32::try_from(after).unwrap_or(u32::MAX);
    MarkerAction::NameRulerLane {
        lane,
        name: format!("Lane {}", after + 1),
    }
    .into()
}

/// The marks of `project` selected, as rows.
#[must_use]
pub fn chosen(project: &ProjectState, selected: &[MarkId]) -> Vec<Row> {
    rows(&project.marks, selected).into_iter().filter(|row| row.selected).collect()
}

/// Whether `row`'s lane is what it is, so picking its lane is picking its
/// kind.
#[must_use]
pub fn lane_is_kind(row: &Row) -> bool {
    row.end.is_some() && matches!(row.lane, SONG_LANE | SECTIONS_LANE) && row.kind != Kind::Region
}

/// `0xRRGGBB` as CSS: `#rrggbb`.
#[must_use]
pub fn css(colour: Option<u32>) -> String {
    colour.map_or_else(|| "transparent".to_owned(), |rgb| format!("#{:06x}", rgb & 0x00ff_ffff))
}
