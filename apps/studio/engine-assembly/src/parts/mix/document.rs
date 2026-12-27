//! A session notification carries the entire project, even for one fader.
//! Apply just that control when it accounts for the entire difference.
//! Explicit follows (devices, taps, presets, opening a song) always rebuild.

use super::{Mix, Plays, Song};
use mixer::{MixerAction, StripId};
use project::ProjectState;
use strip_fader::strips;
use track::TrackId;

/// One pass when player membership changes. Moving an item along a
/// track doesn't change membership or the order (item id).
#[derive(Default)]
pub(super) struct ByTrack(std::collections::BTreeMap<TrackId, Vec<item::ItemId>>);

impl ByTrack {
    pub(super) fn new(project: &ProjectState) -> Self {
        let mut by_track = Self::default();
        for item in project.items.all() {
            by_track.0.entry(item.track).or_default().push(item.id);
        }
        by_track
    }

    pub(super) fn on<'a>(&'a self, project: &'a ProjectState, track: TrackId) -> impl Iterator<Item = &'a item::Item> {
        self.0.get(&track).into_iter().flatten().filter_map(|id| project.items.get(*id))
    }
}

pub(crate) struct Last {
    pub(super) by_track: ByTrack,
    pub(super) original: ProjectState,
    pub(super) frozen: Option<ProjectState>,
    pub(super) files: crate::freeze::Files,
}

impl Last {
    fn moved(&mut self, now: &ProjectState) -> Option<(TrackId, &'static str)> {
        let ids = now.items.changed_since(&self.original.items);
        let [id] = ids.as_ref() else { return None };
        let item = now.items.get(*id)?;
        let mut was = self.original.items.get(*id)?.clone();
        was.position = item.position;
        if was != *item || crate::freeze::cache(item) || now.editing.group_of(item.track).is_some() || !self.files.unchanged() {
            return None;
        }
        let kind = match item.kind.as_str() {
            midi_item::KIND => midi_item::KIND,
            audio_item::KIND => audio_item::KIND,
            _ => return None,
        };
        self.original.items = now.items.clone();
        if !self.original.same_as(now) {
            return None;
        }
        if let Some(heard) = &mut self.frozen {
            heard.items.get(*id)?;
            heard.items.restore(*id, Some(item.clone()));
        }
        Some((item.track, kind))
    }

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
    /// The player or fader is current. Update Buffer Guard from the same
    /// playback projection so a pre-rendered block cannot hide the edit.
    fn followed_part(&mut self) {
        let last = self.previous.take().expect("an incremental follow has a previous project");
        self.follow_sides(last.frozen.as_ref().unwrap_or(&last.original));
        self.previous = Some(last);
    }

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
        {
            if !previous.original.items.shares(&project.items) {
                if let Some((track, kind)) = previous.moved(project)
                    && let Some(player) = self.players.get(&(track, kind))
                    && (kind != midi_item::KIND
                        || (!self.claimed.contains(&track) && !self.effects.values().any(|node| node.instance.is_some())))
                {
                    let project = previous.frozen.as_ref().unwrap_or(project);
                    let plays: Vec<_> = self
                        .kinds
                        .players()
                        .map(|part| Plays {
                            kind: part.kind(),
                            outputs: part.outputs(),
                        })
                        .collect();
                    let items = super::pieces(
                        project,
                        track,
                        kind,
                        &plays,
                        &self.kinds,
                        &mut self.checked,
                        previous.by_track.on(project, track),
                    );
                    let song = Song {
                        tempo: &project.tempo,
                        timebases: &project.timebases,
                        envelopes: &strips::item_envelopes(project),
                    };
                    player.follow(&items.iter().collect::<Vec<_>>(), &song);
                    if let Some((start, _)) = self.looping {
                        player.land_loop(start);
                    }
                    return self.followed_part();
                }
                return self.follow(project);
            }
            let Some(strip) = previous.level(project) else {
                return self.follow(project);
            };
            let previous = self.previous.as_ref().expect("checked above");
            let project = previous.frozen.as_ref().unwrap_or(project);
            let (loading, waiting) = self.loading_strips(project);
            match strip {
                StripId::Master(_) => {
                    let mut settings = strips::master_settings(project);
                    settings.silent |= waiting || self.following;
                    self.master.follow(settings, strips::master_lanes(project));
                    return self.followed_part();
                }
                StripId::Track(id) => {
                    if let Some(fader) = self.faders.get_mut(&id) {
                        let mut settings = strips::track_settings(project, id);
                        settings.silent |= loading.contains(&id);
                        fader.follow(settings, strips::track_lanes(project, id));
                        return self.followed_part();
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
    fn movement_visits_only_the_destination_player_and_its_items() {
        let one = TrackId(1);
        let two = TrackId(2);
        let song = ProjectState::from_parts(
            [Track::new(one, "Kit"), Track::new(two, "Guide")],
            (1..=25736).map(|n| item::Item::new(item::ItemId(n), if n == 1 { one } else { two }, audio_item::KIND, n as f64, 1.0)),
        );
        let mut previous = Last {
            original: song.clone(),
            frozen: None,
            files: Default::default(),
            by_track: ByTrack::new(&song),
        };
        let mut moved = song.clone();
        moved.items.update_one(item::ItemId(1), |item| {
            Some(item::Item {
                position: 7.,
                ..item.clone()
            })
        });
        let (track, kind) = previous.moved(&moved).unwrap();
        assert_eq!((track, kind), (one, audio_item::KIND));
        assert_eq!(previous.by_track.on(&moved, track).map(|i| i.position).collect::<Vec<_>>(), [7.]);
        assert_eq!(previous.moved(&song), Some((one, audio_item::KIND)));
        moved.items.update_one(item::ItemId(1), |item| {
            Some(item::Item {
                track: two,
                ..item.clone()
            })
        });
        assert_eq!(previous.moved(&moved), None);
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
