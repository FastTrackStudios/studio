//! What in a mix is silent, doubled, left over or wrongly routed
//! (`mix_check.check_mix`). [`check`] reads the song, [`points`] and [`heard`]
//! what a stretch of it sounded like. Nothing here changes a song: a
//! [`Finding`] says what was found and why it's listed, and a [`Fix`] is
//! actions for whoever reads it to run.
//!
//! A false alarm costs more than a miss, so each rule asks for what is sure:
//! it names its evidence, and leaves out what's commonly done on purpose (a
//! parallel bus with effects on it, a moving envelope, a track muted by an
//! automation that also lets it through). Where only a person can know whether
//! it's meant, it asks. What is meant is marked so, and stays quiet.
#![forbid(unsafe_code)]

mod effects;
mod kits;
mod levels;
mod listened;
mod ways;

use std::collections::BTreeSet;

use effect_chains::Owner;
use project::{ProjectAction, ProjectState};
use serde::{Deserialize, Serialize};
use signal::Block;
use track::TrackId;

pub use kits::{Drum, Kits, Mic};
pub use listened::{Levels, frames, heard, levels, points};

/// The settings of one of our own effects and what each is at; none for a
/// hosted plug-in, or a whole chain.
pub type Settings<'a> = &'a dyn Fn(&Block) -> Option<Vec<(parameters::Parameter, f64)>>;

/// What kind of thing was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Something is soloed, so the rest isn't heard.
    SoloOn,
    /// It has audio, and none of it reaches the mix.
    NotHeard,
    /// Its own effects let nothing through.
    SilencedByEffects,
    /// A trigger, guide, click or cue track that reaches the master.
    NotForTheMix,
    /// The same sound arrives twice.
    Doubled,
    /// Tracks of one folder that take from each other.
    Cancelling,
    /// A sampled drum's mics away from the balance of the kit it came from.
    SampleLevel,
    /// An effect's key that does nothing.
    Key,
    /// A fader or pan held elsewhere by automation.
    HeldByAutomation,
    /// On, and changing nothing.
    IdleEffect,
    /// Bypassed.
    BypassedEffects,
}

/// The one press that puts a finding right, where that's safe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    /// What it does: "Unmute Kick In".
    pub does: String,
    /// The actions, each as a front end sends it; one undo step together.
    pub actions: Vec<serde_json::Value>,
}

/// One thing found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// The same for the same thing each time: what it's marked as meant by.
    pub key: String,
    pub kind: Kind,
    /// Where it is, the one to look at first; none on the master.
    pub tracks: Vec<TrackId>,
    /// The effect, when it's one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u64>,
    /// What was found: "Kick In isn't heard: it's muted".
    pub what: String,
    /// Why it's listed: what was seen, and what it does to the mix.
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    /// Marked as meant.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub intended: bool,
}

/// A mix checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// How many are marked as meant (listed only when asked for).
    pub intended: usize,
    /// What wasn't looked at, and how to have it.
    pub not_checked: Vec<String>,
    /// What can't be told, and what was left out as set aside ([`notes`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Report {
    /// `found` as it's told: those of `tracks` and what's inside them (all,
    /// with none named), the worst first, those marked as meant counted and
    /// left out unless `with_intended`.
    #[must_use]
    pub fn of(project: &ProjectState, found: Vec<Finding>, tracks: &BTreeSet<TrackId>, with_intended: bool, listened: bool) -> Report {
        let mut findings: Vec<Finding> = found
            .into_iter()
            .filter(|one| tracks.is_empty() || one.tracks.iter().any(|id| inside(project, tracks, *id)))
            .map(|one| Finding {
                intended: project.script_state.get(None, mix_check::INTENDED, &one.key).is_some(),
                ..one
            })
            .collect();
        findings.sort_by_key(|one| one.kind);
        let intended = findings.iter().filter(|one| one.intended).count();
        findings.retain(|one| with_intended || !one.intended);
        let not_checked = if listened {
            Vec::new()
        } else {
            vec!["Whether an effect lets nothing through, and whether microphones cancel each other, takes listening: ask again with `listen: {from, to}`, a stretch where everything plays.".to_owned()]
        };
        Report {
            findings,
            intended,
            not_checked,
            notes: Vec::new(),
        }
    }
}

/// Whether `track` is one of `tracks` or inside one; all are, with none named.
fn inside(project: &ProjectState, tracks: &BTreeSet<TrackId>, track: TrackId) -> bool {
    let up = core::iter::successors(Some(track), |id| project.tracks.get(*id)?.parent);
    tracks.is_empty() || up.take(project.tracks.all().len() + 1).any(|id| tracks.contains(&id))
}

/// `action` as a front end sends it, `contract` in its name.
fn call(contract: &str, action: &impl Serialize) -> Option<serde_json::Value> {
    let mut value = serde_json::to_value(action).ok()?;
    let name = format!("{contract}.{}", value.get("action")?.as_str()?);
    value["action"] = name.into();
    Some(value)
}

/// `actions` as one press that does `does`; none where one can't be sent.
fn fix(does: impl Into<String>, actions: &[ProjectAction]) -> Option<Fix> {
    let calls: Option<Vec<_>> = actions
        .iter()
        .map(|action| match action {
            ProjectAction::Mixer(action) => call("mixer", action),
            ProjectAction::Routing(action) => call("routing", action),
            ProjectAction::Effects(action) => call("effects", action),
            ProjectAction::Automation(action) => call("automation", action),
            _ => None,
        })
        .collect();
    Some(Fix {
        does: does.into(),
        actions: calls.filter(|calls| !calls.is_empty())?,
    })
}

/// What a track is called where it's spoken of.
fn name(project: &ProjectState, id: TrackId) -> String {
    let named = project.tracks.get(id).map(|track| track.name.trim().to_owned());
    named.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("Track {}", id.0))
}

/// Whose chain it is.
fn owner_name(project: &ProjectState, owner: Owner) -> String {
    match owner {
        Owner::Track(id) => name(project, id),
        Owner::Input(id) => format!("{}'s input", name(project, id)),
        Owner::Item(id) => {
            let track = project.items.get(id).map(|item| item.track);
            track.map_or_else(|| "An item".to_owned(), |track| format!("An item on {}", name(project, track)))
        }
        Owner::Master => "The master".to_owned(),
        Owner::Mastering => "The mastering section".to_owned(),
        Owner::Monitoring => "The monitoring".to_owned(),
    }
}

fn owner_tracks(project: &ProjectState, owner: Owner) -> Vec<TrackId> {
    match owner {
        Owner::Track(id) | Owner::Input(id) => vec![id],
        Owner::Item(id) => project.items.get(id).map(|item| item.track).into_iter().collect(),
        Owner::Master | Owner::Mastering | Owner::Monitoring => Vec::new(),
    }
}

/// `names` as a list, the first few when there are many.
fn listed(names: &[String]) -> String {
    const SHOWN: usize = 6;
    let shown = names[..names.len().min(SHOWN)].join(", ");
    match names.len().checked_sub(SHOWN) {
        Some(more) if more > 0 => format!("{shown} and {more} more"),
        _ => shown,
    }
}

fn counted(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// A gain as it's read.
fn db(gain: f64) -> f64 {
    20.0 * gain.abs().max(1e-10).log10()
}

/// What's found in the song alone, its samplers' drums read by [`Kits`].
#[must_use]
pub fn check(project: &ProjectState, settings: Settings<'_>, kits: &Kits) -> Vec<Finding> {
    let mut found = ways::check(project);
    found.extend(kits::check(project, kits));
    found.extend(levels::check(project));
    found.extend(effects::check(project, settings));
    found
}

/// What isn't listed and why: drums whose kit nobody can tell, and audio that
/// isn't heard on tracks named as set aside.
#[must_use]
pub fn notes(project: &ProjectState, kits: &Kits) -> Vec<String> {
    let mut notes = kits::unknown(project, kits);
    notes.extend(ways::aside(project));
    notes
}

#[cfg(test)]
mod tests;
