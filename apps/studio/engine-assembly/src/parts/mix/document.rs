//! A session notification carries the entire project, even for one fader.
//! Apply just that control when it accounts for the entire difference.
//! Explicit follows (devices, taps, presets, opening a song) always rebuild.

use super::Mix;
use mixer::{MixerAction, StripId};
use project::ProjectState;
use strip_fader::strips;

pub(crate) struct Last {
    pub(super) original: ProjectState,
    pub(super) frozen: Option<ProjectState>,
    pub(super) files: crate::freeze::Files,
}

impl Last {
    fn level(&mut self, now: &ProjectState) -> Option<StripId> {
        let (id, action) = level(&mut self.original, now)?;
        if !self.files.unchanged() {
            return None;
        }
        if let Some(heard) = &mut self.frozen {
            heard.mixer = heard.mixer.apply(&heard.tracks, &action).ok()?;
        }
        Some(id)
    }
}

impl Mix {
    pub(crate) fn follow_document(&mut self, project: &ProjectState) {
        if !self.uncommitted
            && self.coming.is_none()
            && self.opening_at.is_none()
            && self.swapped.is_empty()
            && !self.loading.loading()
            && !self.hearing.is_reference()
            && !self.compared.on
            && self.chart_piano.is_none()
            && let Some(previous) = &mut self.previous
            && let Some(strip) = previous.level(project)
        {
            let previous = self.previous.as_ref().expect("checked above");
            let project = previous.frozen.as_ref().unwrap_or(project);
            let (loading, waiting) = self.loading_strips(project);
            match strip {
                StripId::Master(_) => {
                    let mut settings = strips::master_settings(project);
                    settings.silent |= waiting || self.following;
                    self.master.follow(settings, strips::master_lanes(project));
                    return;
                }
                StripId::Track(id) => {
                    if let Some(fader) = self.faders.get_mut(&id) {
                        let mut settings = strips::track_settings(project, id);
                        settings.silent |= loading.contains(&id);
                        fader.follow(settings, strips::track_lanes(project, id));
                        return;
                    }
                }
            }
        }
        self.follow(project);
    }
}

/// Advance the last read by one gain or pan. A failed match discards
/// this scratch read in the caller's full follow.
fn level(previous: &mut ProjectState, now: &ProjectState) -> Option<(StripId, MixerAction)> {
    let old = &previous.mixer;
    let new = &now.mixer;
    let (id, was, is) = if old.master != new.master {
        (StripId::MASTER, old.master, new.master)
    } else {
        let (track, _) = old.strips().chain(new.strips()).find(|(id, _)| old.strip(*id) != new.strip(*id))?;
        (track.into(), old.strip(track), new.strip(track))
    };
    let action = if was.gain != is.gain {
        // VCA followers also need their fader or pre-FX lanes updated.
        if let StripId::Track(track) = id
            && now
                .groups
                .all()
                .any(|(_, group)| group.role(track, group::Family::Vca).is_some_and(|role| role.leads()))
        {
            return None;
        }
        MixerAction::SetVolume { id, gain: is.gain }
    } else if was.pan != is.pan {
        MixerAction::SetPan { id, pan: is.pan }
    } else {
        return None;
    };
    previous.mixer = old.apply(&previous.tracks, &action).ok()?;
    previous.same_as(now).then_some((id, action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackId};

    fn level(previous: &mut ProjectState, now: &ProjectState) -> Option<StripId> {
        super::level(previous, now).map(|(id, _)| id)
    }

    #[test]
    fn only_a_single_fader_skips_the_players() {
        let track = TrackId(1);
        let song = ProjectState::from_parts([Track::new(track, "Kit")], []);
        for id in [StripId::MASTER, track.into()] {
            let moved = song.apply(&MixerAction::SetVolume { id, gain: 0.5 }.into()).unwrap();
            let mut read = song.clone();
            assert_eq!(level(&mut read, &moved), Some(id));
            assert_eq!(level(&mut read, &song), Some(id));
            let muted = moved.apply(&MixerAction::SetMute { id, muted: true }.into()).unwrap();
            assert_eq!(level(&mut song.clone(), &muted), None);
            let both = moved.apply(&MixerAction::SetPan { id, pan: 0.25 }.into()).unwrap();
            assert_eq!(level(&mut song.clone(), &both), None);
            assert_eq!(level(&mut moved.clone(), &both), Some(id));
        }
    }
}
