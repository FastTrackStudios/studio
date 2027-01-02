//! Gain staging: tracks measured where their trim or fader is and brought
//! to a loudness, as one undo step (`gain_staging.match_loudness`).

#[allow(unused_imports)]
use crate::*;

use gain_staging::{GainStagingAction, Heard, MatchLoudness, Refused, Staged, Where, moves};
use render::Tap;

/// Where a control of `strip` stands, dB.
fn set_db(strip: &mixer::Strip, control: Where) -> f64 {
    match control {
        Where::Trim => strip.trim,
        Where::Fader | Where::LockShortTerm => 20.0 * strip.gain.max(1e-8).log10(),
    }
}

/// What makes `staged`'s moves on the song as it is `now`: each track's trim
/// or fader set. Measuring takes a while: one somebody moved since stays
/// where they put it, one taken out is no one's.
#[must_use]
pub fn gain_staged(staged: &Staged, now: &project::ProjectState) -> Vec<project::ProjectAction> {
    let as_measured = |moved: &gain_staging::Move| {
        let is = set_db(&now.mixer.strip(moved.track), staged.control);
        now.tracks.get(moved.track).is_some() && (is - (moved.to_db - moved.by_db)).abs() < 1e-6
    };
    if staged.control == Where::LockShortTerm {
        let Some(m) = staged
            .moves
            .first()
            .filter(|m| m.held.is_none() && as_measured(m) && !now.mixer.strip(m.track).volume_locked)
        else {
            return Vec::new();
        };
        let id = mixer::StripId::Track(m.track);
        return vec![
            project::ProjectAction::Mixer(mixer::MixerAction::SetVolume {
                id,
                gain: 10_f64.powf(m.to_db / 20.),
            }),
            project::ProjectAction::Mixer(mixer::MixerAction::SetVolumeLocked {
                id,
                locked: true,
                // What it's checked against from now on, and where the move put it.
                level: Some(mixer::LockedLevel {
                    target_lufs: staged.target.lufs,
                    measured_lufs: m.short_term_max_lufs + m.by_db,
                    tolerance_lu: mixer::LEVEL_TOLERANCE,
                }),
            }),
        ];
    }
    let moved = staged.moves.iter().filter(|moved| moved.by_db != 0.0 && as_measured(moved));
    moved
        .map(|moved| {
            project::ProjectAction::Mixer(match staged.control {
                Where::Trim => mixer::MixerAction::SetTrim {
                    id: moved.track,
                    db: moved.to_db,
                },
                Where::Fader | Where::LockShortTerm => mixer::MixerAction::SetVolume {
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

/// Whether `track`'s fader moves another of `asked`, or another's moves it,
/// by the folders and buses sound goes on through: moved `together`, a track inside
/// one asked for goes with it; each alone, the folder's level is what the
/// tracks inside it make it.
fn nested(state: &project::ProjectState, asked: &MatchLoudness, track: track::TrackId) -> bool {
    if asked.control == Where::Trim {
        return false;
    }
    // Every track `id`'s fader is heard through: its folder, what it's sent
    // to after its fader, and what those go on to. Moved together, only a
    // bus that is all its way out carries it; an effect's send beside its
    // folder leaves the sound itself where it was.
    let over = |id: track::TrackId| {
        let mut through = std::collections::BTreeSet::new();
        let mut next = vec![id];
        while let Some(id) = next.pop() {
            let parent = state.tracks.get(id).and_then(|track| track.parent);
            let sent = state.routing.sends_from(id).filter_map(|send| match send.to {
                routing::Destination::Track { track, channels } => {
                    let carries = !asked.together || !state.routing.parent_send(id) && send.output != Some(false);
                    let heard = carries && channels.start < 2 && send.audio.is_some() && !send.muted && send.tap == routing::Tap::PostFader;
                    heard.then_some(track)
                }
                routing::Destination::Hardware { .. } => None,
            });
            let on = parent.filter(|_| state.routing.parent_send(id)).into_iter().chain(sent);
            next.extend(on.filter(|track| through.insert(*track)));
        }
        through
    };
    if asked.together {
        over(track).iter().any(|on| *on != track && asked.tracks.contains(on))
    } else {
        asked.tracks.iter().any(|inside| *inside != track && over(*inside).contains(&track))
    }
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
        let staged = crate::parts::render::beside_the_sound(|| self.match_loudness(asked)).map_err(actions::Refusal::GainStaging)?;
        if staged.done {
            let made = gain_staged(&staged, &self.project.state());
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
        if asked.control != Where::Trim && !asked.dry_run && asked.tracks.iter().any(|id| state.mixer.strip(*id).volume_locked) {
            return Err(Refused::Locked);
        }
        let at = match asked.control {
            Where::Trim => Tap::PreFx,
            Where::Fader | Where::LockShortTerm => Tap::PostFader,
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
        let heard = self.levels.get(&listen).map_err(|why| match why {
            render::ListenError::Cancelled => Refused::Stopped,
            why => Refused::NotMeasured { why: why.to_string() },
        })?;
        let heard: Vec<Heard> = listen
            .points
            .iter()
            .zip(heard)
            .map(|(point, loudness)| {
                let strip = state.mixer.strip(point.track);
                Heard {
                    track: point.track,
                    integrated_lufs: loudness.integrated_lufs,
                    short_term_max_lufs: loudness.short_term_max_lufs,
                    true_peak_dbtp: loudness.true_peak_dbtp,
                    set_db: set_db(&strip, asked.control),
                    received: receives(&state, point.track),
                    nested: nested(&state, asked, point.track),
                }
            })
            .collect();
        let moves = moves(&heard, asked.target, asked.control, asked.together);
        if moves.iter().all(|moved| moved.held == Some(gain_staging::Held::Silent)) {
            return Err(Refused::Silent);
        }
        if asked.control == Where::LockShortTerm && !asked.dry_run && moves.iter().any(|m| m.held.is_some()) {
            return Err(Refused::Unreachable);
        }
        Ok(Staged {
            control: asked.control,
            target: asked.target,
            moves,
            done: !asked.dry_run,
        })
    }
}
