//! Gain staging: tracks measured where their trim or fader is and brought
//! to a loudness, as one undo step (`gain_staging.match_loudness`).

#[allow(unused_imports)]
use crate::*;

use gain_staging::{GainStagingAction, Heard, MatchLoudness, Refused, Staged, Where, moves};
use render::{Listening as _, Tap};

/// What makes `staged`'s moves: each track's trim or fader set.
#[must_use]
pub fn gain_staged(staged: &Staged) -> Vec<project::ProjectAction> {
    let moved = staged.moves.iter().filter(|moved| moved.by_db != 0.0);
    moved
        .map(|moved| {
            project::ProjectAction::Mixer(match staged.control {
                Where::Trim => mixer::MixerAction::SetTrim {
                    id: moved.track,
                    db: moved.to_db,
                },
                Where::Fader => mixer::MixerAction::SetVolume {
                    id: mixer::StripId::Track(moved.track),
                    gain: 10_f64.powf(moved.to_db / 20.0),
                },
            })
        })
        .collect()
}

/// Whether `track` plays what other tracks give it: a folder with something
/// in it, or one that's sent sound (a key isn't heard).
fn receives(state: &project::ProjectState, track: track::TrackId) -> bool {
    let into = |send: &routing::Send| match send.to {
        routing::Destination::Track { track: to, channels } => to == track && channels.start < 2 && send.audio.is_some() && !send.muted,
        routing::Destination::Hardware { .. } => false,
    };
    let inside = |one: &track::Track| one.parent == Some(track) && state.routing.parent_send(one.id);
    state.tracks.all().iter().any(inside) || state.routing.sends().iter().any(into)
}

impl Engine {
    /// [`run`](Self::run)'s gain-staging actions.
    pub(crate) fn run_gain_staging(
        &self,
        action: &actions::Action,
        _request: Asked,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::GainStaging(GainStagingAction::MatchLoudness(asked)) = action else {
            unreachable!("routed here by `run`")
        };
        let staged = self.match_loudness(asked).map_err(actions::Refusal::GainStaging)?;
        if staged.done {
            let made = gain_staged(&staged);
            if !made.is_empty() {
                self.project.execute_all(made)?;
            }
        }
        Ok(Some(serde_json::to_value(staged).expect("our own values serialize")))
    }

    /// What `asked` moves: each track heard where its control is.
    fn match_loudness(&self, asked: &MatchLoudness) -> Result<Staged, Refused> {
        asked.check()?;
        let state = self.project.state();
        if let Some(track) = asked.tracks.iter().find(|track| state.tracks.get(**track).is_none()) {
            return Err(Refused::NoSuchTrack { track: *track });
        }
        let at = match asked.control {
            Where::Trim => Tap::PreFx,
            Where::Fader => Tap::PostFader,
        };
        let listen = render::Listen {
            points: asked
                .tracks
                .iter()
                .map(|track| render::Point {
                    track: *track,
                    at: at.clone(),
                })
                .collect(),
            span: asked.span.unwrap_or(render::Span {
                from: 0.0,
                to: state.end(),
            }),
            solo: Default::default(),
            fresh: false,
            exact: false,
            bands: Default::default(),
        };
        let heard = self
            .listening
            .listen(listen)
            .map_err(|why| Refused::NotMeasured { why: why.to_string() })?;
        let heard: Vec<Heard> = heard
            .points
            .iter()
            .map(|point| {
                let strip = state.mixer.strip(point.point.track);
                Heard {
                    track: point.point.track,
                    integrated_lufs: point.figures.loudness.integrated_lufs,
                    true_peak_dbtp: point.figures.loudness.true_peak_dbtp,
                    set_db: match asked.control {
                        Where::Trim => strip.trim,
                        Where::Fader => 20.0 * strip.gain.max(1e-8).log10(),
                    },
                    received: receives(&state, point.point.track),
                }
            })
            .collect();
        let moves = moves(&heard, asked.target, asked.control, asked.together);
        if moves.iter().all(|moved| moved.held == Some(gain_staging::Held::Silent)) {
            return Err(Refused::Silent);
        }
        Ok(Staged {
            control: asked.control,
            target: asked.target,
            moves,
            done: !asked.dry_run,
        })
    }
}
