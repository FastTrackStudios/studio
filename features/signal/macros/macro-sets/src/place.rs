//! A track, as the sets see it: its effects, and those of the tracks in it.

use effect_chains::Owner;
use mixer::{PanMode, Strip};
use project::ProjectState;
use signal::{Chain, Macro};
use track::TrackId;

/// A track inside another, however deep, that is heard; or one beside it that
/// only its tracks are sent to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inside<'a> {
    pub owner: signal::Owner,
    pub name: &'a str,
    pub chain: Option<&'a Chain>,
    pub strip: Strip,
}

/// Whose macros they are, and what there is to move.
#[derive(Debug, Clone, PartialEq)]
pub struct Place<'a> {
    pub owner: Owner,
    /// Its name, then its folders' from the inside out. The master has none.
    pub names: Vec<&'a str>,
    pub chain: Option<&'a Chain>,
    pub strip: Strip,
    /// Whether its strip can be made narrower ([`PanMode::StereoPan`]).
    pub has_width: bool,
    /// In their order.
    pub inside: Vec<Inside<'a>>,
    /// The macros of every other track: its folders' may move its effects.
    pub others: Vec<&'a Macro>,
}

impl<'a> Place<'a> {
    /// `owner` in `project`. `None` for one that isn't there, or that isn't a
    /// strip (what an item or the monitoring goes through).
    #[must_use]
    pub fn of(project: &'a ProjectState, owner: Owner) -> Option<Self> {
        let (names, strip, inside) = match owner {
            Owner::Track(track) => {
                project.tracks.get(track)?;
                (names(project, track), project.mixer.strip(track), inside(project, track))
            }
            Owner::Master => (Vec::new(), project.mixer.master, Vec::new()),
            Owner::Input(_) | Owner::Item(_) | Owner::Monitoring | Owner::Mastering => return None,
        };
        Some(Self {
            owner,
            names,
            chain: project.effects.chain(owner),
            strip,
            has_width: strip.pan_mode.unwrap_or(project.mixer.pan_mode) == PanMode::StereoPan,
            inside,
            others: {
                let others = project.effects.chains().iter().filter(|owned| owned.owner != owner);
                others.flat_map(|owned| &owned.chain.macros).collect()
            },
        })
    }

    #[must_use]
    pub fn is_master(&self) -> bool {
        self.owner == Owner::Master
    }
}

fn names(project: &ProjectState, track: TrackId) -> Vec<&str> {
    let mut names = Vec::new();
    let mut at = project.tracks.get(track);
    // At most as deep as there are tracks, whatever a merge left.
    while let Some(track) = at.filter(|_| names.len() < project.tracks.len()) {
        names.push(track.name.as_str());
        at = track.parent.and_then(|parent| project.tracks.get(parent));
    }
    names
}

fn inside(project: &ProjectState, folder: TrackId) -> Vec<Inside<'_>> {
    let is_inside = |track: TrackId| project.tracks.is_within(track, folder);
    // Beside it, and played by nothing but what is in it: its parallel copy.
    let is_its_copy = |track: TrackId| {
        let mut sources = project.routing.receives(track).map(|send| send.from).peekable();
        !project.tracks.is_within(folder, track) && sources.peek().is_some() && sources.all(is_inside)
    };
    let is_in_it = |track: TrackId| track != folder && (is_inside(track) || is_its_copy(track));
    // Muted itself, or by a folder between it and this one. (With this one
    // muted all of it is still its own to set.)
    let is_heard = |track: TrackId| {
        let mut at = Some(track);
        while let Some(id) = at.filter(|id| *id != folder) {
            if project.mixer.strip(id).muted {
                return false;
            }
            at = project.tracks.get(id).and_then(|track| track.parent);
        }
        true
    };
    let all = project.tracks.all().iter().filter(|track| is_in_it(track.id) && is_heard(track.id));
    all.map(|track| Inside {
        owner: signal::Owner::Track(track.id.0),
        name: &track.name,
        chain: project.effects.chain(Owner::Track(track.id)),
        strip: project.mixer.strip(track.id),
    })
    .collect()
}
