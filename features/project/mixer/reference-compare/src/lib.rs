//! The mix against a reference: the same song heard as it's mixed, or as a
//! reference track plays it, at one press and at one loudness, from the
//! same place. The reference is a track of the song's own
//! (`song_base::reference_tracks`: a `Reference` track or folder), or any
//! track chosen.
//!
//! What's heard of a project while the reference is heard is a pure rule,
//! [`heard`]: the reference alone (soloed, unmuted), past the master's
//! effects, its mastering section and its envelopes, at the level that matches it. No track is added
//! or taken away, so the engine's graph stays as it is and the change is a
//! fader's glide. Never a step in the song's history, and never saved: only which
//! track it is belongs to the song.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::string::String;

use automation::ModeOwner;
use effect_chains::Owner;
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::ChainAction;
use track::TrackId;

#[cfg(test)]
mod tests;

/// The furthest a reference is moved down to match, dB.
pub const MOST_DB: f64 = 24.0;
/// The furthest up: as far as the master's fader goes ([`mixer::MAX_GAIN`]).
pub const MOST_UP_DB: f64 = 12.0;

/// What a comparison is set to: the engine's own, but for the track, which
/// is the song's ([`mixer::Mixer::reference`]).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Compared {
    /// The reference is heard, in the mix's place.
    pub on: bool,
    /// How far the reference is moved to match the mix, dB.
    pub db: f64,
    /// The track compared with; none, the song's own reference tracks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<TrackId>,
}

/// An action on the comparison, as JSON `{"action": "hear", "reference": true}`.
/// Each answers with what it's set to ([`Compared`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReferenceAction {
    /// Hear the reference (`true`) or the mix, from where the song is.
    HearReference { reference: bool },
    /// Hear the other one.
    Swap,
    /// Move the reference by `db`, by hand.
    SetLevel { db: f64 },
    /// Compare with `track`; left out, with the song's own reference tracks.
    /// Kept with the song: [`MixerAction::SetReference`].
    Choose {
        #[serde(default)]
        track: Option<TrackId>,
    },
    /// Bring the reference to the mix's loudness: both measured from `from`
    /// to `to` seconds (left out, the whole song). `mix_lufs` is the mix's
    /// loudness there, when it's been measured as it played; left out, the
    /// mix is rendered to measure it.
    Match {
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        mix_lufs: Option<f64>,
    },
}

/// Why a comparison's action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refused {
    #[error("the song has no reference: name a track or a folder Reference, or choose one")]
    NoReference,
    #[error("the song has no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("a level is a number of dB")]
    NotALevel,
    #[error("there's nothing to match: {what} is silent there")]
    Silent { what: String },
    #[error("it couldn't be kept with the song: {why}")]
    NotKept { why: String },
    #[error("it couldn't be measured: {why}")]
    NotMeasured { why: String },
}

/// The tracks heard as the reference: `track` and all inside it, or the
/// song's own.
#[must_use]
pub fn tracks(project: &ProjectState, track: Option<TrackId>) -> BTreeSet<TrackId> {
    let Some(chosen) = track else {
        return song_base::reference_tracks(&project.tracks);
    };
    project
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| *id == chosen || over(project, *id).any(|folder| folder == chosen))
        .collect()
}

/// The folders `track` is in, the nearest first.
fn over(project: &ProjectState, track: TrackId) -> impl Iterator<Item = TrackId> + '_ {
    let parent = |id: TrackId| project.tracks.get(id).and_then(|track| track.parent);
    // Never more folders than tracks: a document with a loop ends too.
    core::iter::successors(parent(track), move |id| parent(*id)).take(project.tracks.all().len())
}

/// The gain `track`'s sound has on its way to the master besides its trim:
/// its fader's and those of the folders it goes up through.
#[must_use]
pub fn faders(project: &ProjectState, track: TrackId) -> f64 {
    let mut gain = project.mixer.strip(track).gain;
    let mut at = track;
    for folder in over(project, track) {
        if !project.routing.parent_send(at) {
            break;
        }
        gain *= project.mixer.strip(folder).gain;
        at = folder;
    }
    gain
}

/// `compared` after `action`, over `project`; [`ReferenceAction::Match`] is
/// what [`matched`] says of the loudness measured, so it changes nothing here.
///
/// # Errors
///
/// A track that isn't there, a level that isn't a number, or the reference
/// asked for in a song without one.
pub fn after(compared: Compared, project: &ProjectState, action: &ReferenceAction) -> Result<Compared, Refused> {
    let hear = |on: bool| {
        if on && tracks(project, compared.track).is_empty() {
            Err(Refused::NoReference)
        } else {
            Ok(Compared { on, ..compared })
        }
    };
    match action {
        ReferenceAction::HearReference { reference } => hear(*reference),
        ReferenceAction::Swap => hear(!compared.on),
        ReferenceAction::SetLevel { db } if db.is_finite() => Ok(Compared {
            db: db.clamp(-MOST_DB, MOST_UP_DB),
            ..compared
        }),
        ReferenceAction::SetLevel { .. } => Err(Refused::NotALevel),
        ReferenceAction::Choose { track: Some(track) } if project.tracks.get(*track).is_none() => {
            Err(Refused::NoSuchTrack { track: *track })
        }
        ReferenceAction::Choose { track } => Ok(chosen(compared, project, *track)),
        ReferenceAction::Match { .. } => Ok(compared),
    }
}

/// `compared` with the reference `project` keeps, whoever chose it.
#[must_use]
pub fn following(compared: Compared, project: &ProjectState) -> Compared {
    chosen(compared, project, project.mixer.reference)
}

/// `compared` with `track`. Another reference isn't at this one's level.
fn chosen(compared: Compared, project: &ProjectState, track: Option<TrackId>) -> Compared {
    if track == compared.track {
        return compared;
    }
    Compared {
        on: compared.on && !tracks(project, track).is_empty(),
        db: 0.0,
        track,
    }
}

/// How far a reference at `reference` LUFS is moved to be as loud as a mix
/// at `mix` LUFS, dB.
///
/// # Errors
///
/// Either is silent there.
pub fn matched(mix: f64, reference: f64) -> Result<f64, Refused> {
    // Quieter than the meters' own gate: nothing was heard.
    let heard = |lufs: f64| lufs.is_finite() && lufs > -70.0;
    match (heard(mix), heard(reference)) {
        (true, true) => Ok((mix - reference).clamp(-MOST_DB, MOST_UP_DB)),
        (false, _) => Err(Refused::Silent { what: "the mix".into() }),
        (_, false) => Err(Refused::Silent {
            what: "the reference".into(),
        }),
    }
}

/// What's heard of `project` while its reference is: the module's rule.
/// None while the mix is heard, or when there's no reference to hear.
#[must_use]
pub fn heard(project: &ProjectState, compared: &Compared) -> Option<ProjectState> {
    if !compared.on {
        return None;
    }
    let reference = tracks(project, compared.track);
    if reference.is_empty() {
        return None;
    }
    let above: BTreeSet<TrackId> = reference
        .iter()
        .flat_map(|id| over(project, *id))
        .filter(|id| !reference.contains(id))
        .collect();
    let mut heard = project.clone();
    heard.automation = heard
        .automation
        .retain_targets(|address| automation::mode_owner_of(address) != Some(ModeOwner::Master));
    let mut run = |action: ProjectAction| {
        // Whatever's refused was already so (no chain to bypass).
        if let Ok(next) = heard.apply(&action) {
            heard = next;
        }
    };
    let gain = mix_variants::db_to_gain(compared.db);
    run(MixerAction::ClearSolo.into());
    run(MixerAction::SetExclusiveSolo { on: false }.into());
    // A track kept through solos would play along with the reference.
    for track in project
        .tracks
        .all()
        .iter()
        .filter(|track| !reference.contains(&track.id) && project.mixer.strip(track.id).solo_safe)
    {
        run(MixerAction::SetSoloSafe { id: track.id, safe: false }.into());
    }
    // At the level its faders say, whatever a pan law takes at the centre of
    // each strip it goes through: what it's measured and matched at.
    let strips = reference.iter().chain(&above).map(|id| StripId::from(*id));
    for id in strips.chain([StripId::MASTER]).collect::<alloc::vec::Vec<_>>() {
        run(MixerAction::SetPanLaw { id, law: Some(1.0) }.into());
    }
    for id in reference {
        run(MixerAction::SetMute {
            id: id.into(),
            muted: false,
        }
        .into());
        run(MixerAction::SetSolo { id, soloed: true }.into());
    }
    let bypassed = |owner: Owner| {
        ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: ChainAction::BypassChain { bypass: true },
        })
    };
    for id in above {
        run(MixerAction::SetMute {
            id: id.into(),
            muted: false,
        }
        .into());
        run(bypassed(Owner::Track(id)));
    }
    let master = StripId::MASTER;
    run(MixerAction::SetMute { id: master, muted: false }.into());
    run(MixerAction::SetPan { id: master, pan: 0.0 }.into());
    run(MixerAction::SetWidth { id: master, width: 1.0 }.into());
    run(MixerAction::SetVolume { id: master, gain }.into());
    run(bypassed(Owner::Master));
    run(bypassed(Owner::Mastering));
    Some(heard)
}
