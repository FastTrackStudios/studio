//! What organising would change, as plain values: a row a change, and the
//! project actions of the rows kept.

use std::collections::{BTreeMap, BTreeSet};

use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::TrackId;
use track_template::{Change, Song, TemplateError, TrackTemplate};

/// What a change is to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Colour,
    Icon,
    Folder,
}

impl Part {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Part::Colour => "Colour",
            Part::Icon => "Icon",
            Part::Folder => "Folder",
        }
    }
}

/// Why a change isn't made unless it's ticked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// Someone chose what's there.
    ByHand,
    /// It would leave others behind in this folder.
    Splits(String),
}

/// One change to one track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub track: TrackId,
    pub name: String,
    pub part: Part,
    /// What's there now and what would be, in words (a colour as
    /// `#rrggbb`); empty: none.
    pub before: String,
    pub after: String,
    pub kept: Option<Kept>,
}

impl Row {
    #[must_use]
    pub fn id(&self) -> RowId {
        (self.track, self.part)
    }
}

pub type RowId = (TrackId, Part);

/// What organising the tracks chosen would change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// By track, in the song's order.
    pub rows: Vec<Row>,
    /// Tracks whose name the template doesn't know: left as they are.
    pub unknown: Vec<String>,
}

impl Plan {
    /// The rows made when nobody says otherwise.
    #[must_use]
    pub fn ticked(&self) -> BTreeSet<RowId> {
        self.rows.iter().filter(|row| row.kept.is_none()).map(Row::id).collect()
    }
}

/// `chosen` in the song's order, those that are there.
fn in_order(project: &ProjectState, chosen: &[TrackId]) -> Vec<TrackId> {
    let all = project.tracks.all().iter().map(|track| track.id);
    all.filter(|id| chosen.contains(id)).collect()
}

/// The folders `track` is in, outermost first.
fn folder_path(project: &ProjectState, track: TrackId) -> String {
    let above = |id: TrackId| project.tracks.get(id).and_then(|track| track.parent);
    let mut path: Vec<&str> = std::iter::successors(above(track), |id| above(*id))
        .filter_map(|id| project.tracks.get(id))
        .map(|track| track.name.as_str())
        .collect();
    path.reverse();
    path.join(" / ")
}

fn hex(colour: Option<u32>) -> String {
    colour.map(|rgb| format!("#{rgb:06x}")).unwrap_or_default()
}

fn filing(project: &ProjectState, template: &TrackTemplate, tracks: &[TrackId]) -> Result<Vec<ProjectAction>, TemplateError> {
    let mut free = project.next_numbers();
    let mut fresh = || free.next().expect("numbers left");
    let song = Song {
        tracks: &project.tracks,
        mixer: &project.mixer,
        routing: &project.routing,
        effects: &project.effects,
    };
    let changes = track_template::file(template, song, tracks, &mut fresh)?;
    Ok(changes
        .into_iter()
        .map(|change| match change {
            Change::Track(action) => ProjectAction::Track(action),
            Change::Mixer(action) => ProjectAction::Mixer(action),
            Change::Routing(action) => ProjectAction::Routing(action),
            Change::Effects(action) => ProjectAction::Effects(action),
            Change::Item(action) => ProjectAction::Item(action),
        })
        .collect())
}

/// What `template` would change on `chosen`: a colour, an icon and a
/// folder each, those that differ. What someone chose, and a move that
/// takes a track away from others in its folder, is only made when ticked.
///
/// # Errors
/// The template can't be used, or the song refuses the moves.
pub fn plan(project: &ProjectState, template: &TrackTemplate, chosen: &[TrackId]) -> Result<Plan, String> {
    let chosen = in_order(project, chosen);
    let actions = filing(project, template, &chosen).map_err(|why| why.to_string())?;
    let after = project.apply_all(&actions).map_err(|why| why.to_string())?;
    let mut left: BTreeMap<TrackId, usize> = BTreeMap::new();
    let parent_in = |song: &ProjectState, id: TrackId| song.tracks.get(id).and_then(|track| track.parent);
    for track in project.tracks.all() {
        if let Some(parent) = track.parent.filter(|parent| parent_in(&after, track.id) == Some(*parent)) {
            *left.entry(parent).or_default() += 1;
        }
    }
    let mut plan = Plan::default();
    for id in chosen {
        let Some(track) = project.tracks.get(id) else { continue };
        if template.find(&track.name).is_none() {
            plan.unknown.push(track.name.clone());
            continue;
        }
        let (look, want) = (project.mixer.look(id), track_template::look_of(template, &track.name));
        let mut row = |part, before: String, after: String, kept| {
            plan.rows.push(Row {
                track: id,
                name: track.name.clone(),
                part,
                before,
                after,
                kept,
            });
        };
        if want.color.is_some() && want.color != look.color {
            row(
                Part::Colour,
                hex(look.color),
                hex(want.color),
                look.color.is_some().then_some(Kept::ByHand),
            );
        }
        if want.icon.is_some() && want.icon != look.icon {
            let had = look.icon.clone();
            let kept = had.is_some().then_some(Kept::ByHand);
            row(Part::Icon, had.unwrap_or_default(), want.icon.unwrap_or_default(), kept);
        }
        if track.parent != parent_in(&after, id) {
            let from = track.parent.filter(|parent| left.contains_key(parent));
            let splits = from.and_then(|parent| project.tracks.get(parent)).map(|folder| folder.name.clone());
            row(
                Part::Folder,
                folder_path(project, id),
                folder_path(&after, id),
                splits.map(Kept::Splits),
            );
        }
    }
    Ok(plan)
}

/// The project actions of the rows of `plan` that are `ticked`, one step.
///
/// # Errors
/// As [`plan`].
pub fn actions(
    project: &ProjectState,
    template: &TrackTemplate,
    plan: &Plan,
    ticked: &BTreeSet<RowId>,
) -> Result<Vec<ProjectAction>, String> {
    let kept = |part: Part| {
        let rows = plan.rows.iter().filter(move |row| row.part == part && ticked.contains(&row.id()));
        rows.map(|row| (row.track, track_template::look_of(template, &row.name)))
    };
    let folders: Vec<TrackId> = kept(Part::Folder).map(|(id, _)| id).collect();
    let mut actions = filing(project, template, &folders).map_err(|why| why.to_string())?;
    actions.extend(kept(Part::Colour).map(|(id, look)| MixerAction::SetColor { id, color: look.color }.into()));
    actions.extend(kept(Part::Icon).map(|(id, look)| MixerAction::SetIcon { id, icon: look.icon }.into()));
    Ok(actions)
}

/// The tracks chosen, with what's inside them, as a template called `name`.
///
/// # Errors
/// No name, or no tracks: in words.
pub fn capture(project: &ProjectState, chosen: &[TrackId], name: &str) -> Result<TrackTemplate, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name the template first.".into());
    }
    let roots: BTreeSet<TrackId> = in_order(project, chosen).into_iter().collect();
    let song = Song {
        tracks: &project.tracks,
        mixer: &project.mixer,
        routing: &project.routing,
        effects: &project.effects,
    };
    let template = track_template::capture(name, &roots, song);
    template.check().map_err(|_| "Select the tracks to save first.".to_owned())?;
    Ok(template)
}
