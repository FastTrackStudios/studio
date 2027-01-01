//! A session notification carries the entire project, even for one fader.
//! Apply just that control when it accounts for the entire difference.
//! Explicit follows (devices, taps, presets, opening a song) always rebuild.

use super::{Mix, Plays, Song};
use mixer::{MixerAction, StripId};
use project::ProjectState;
use strip_fader::strips;
use track::{Track, TrackId};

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
    pub(super) preview: Option<Box<Audition>>,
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
        // A lighting clip that goes with it moves on another track's player.
        if now.items.all().iter().any(|other| lighting_item::goes_with(other, *id)) {
            return None;
        }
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

    /// Whether nothing between the song followed last and `now` is heard:
    /// what no player, fader or effect reads. This is the one it's followed
    /// by then. `by_name`: a set's stems or patches find their tracks by
    /// name, so another name is another mix.
    fn unheard(&mut self, now: &ProjectState, by_name: bool) -> bool {
        let sounds_alike = |was: &[Track], is: &[Track]| {
            was.len() == is.len()
                && was.iter().zip(is).all(|(was, is)| {
                    (!by_name || was.name == is.name)
                        && *was
                            == Track {
                                name: was.name.clone(),
                                height: was.height,
                                edit_locked: was.edit_locked,
                                ..is.clone()
                            }
                })
        };
        let was = &mut self.original;
        if !sounds_alike(was.tracks.all(), now.tracks.all()) || !self.files.unchanged() {
            return false;
        }
        was.tracks.clone_from(&now.tracks);
        was.clip_grid.clone_from(&now.clip_grid);
        was.comments.clone_from(&now.comments);
        was.script_state.clone_from(&now.script_state);
        let Some(mixer) = with_looks_of(was, now) else { return false };
        was.mixer = mixer;
        if let Some(heard) = &mut self.frozen {
            heard.tracks.clone_from(&now.tracks);
        }
        was.same_as(now)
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
        self.monitoring.levels(last.frozen.as_ref().unwrap_or(&last.original));
        self.follow_sides(last.frozen.as_ref().unwrap_or(&last.original));
        self.previous = Some(last);
    }

    pub(crate) fn follow_document(&mut self, project: &ProjectState) {
        if self.elsewhere {
            return;
        }
        // Confirmation of the exact side already playing needs no second
        // player update. Keep even an empty input, so undo can reuse it.
        // A different notification (including an intervening peer edit)
        // must supersede the audition, even for a single fader.
        if self.previous.as_ref().is_some_and(|last| last.preview.is_some()) {
            if !self.confirm_playing(project) {
                self.follow(project);
            }
            return;
        }
        if !self.uncommitted
            && self.coming.is_none()
            && self.opening_at.is_none()
            && self.swapped.is_empty()
            && !self.loading.loading()
            && !self.hears_a_part()
            && !self.compared.on
            && self.chart_piano.is_none()
            && self.clips.is_idle()
            && self.alone.is_empty()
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
                        (track, kind),
                        &plays,
                        &self.kinds,
                        &mut self.checked,
                        &self.strikes,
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
            // The clips launched are none, so their grid isn't heard either.
            if previous.unheard(project, !self.stems.is_empty() || !self.live.patches.is_empty()) {
                return;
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
                        let mut settings = super::with_stems(&self.stems, project, id, strips::track_settings(project, id));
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

/// `was`'s mixer with each track's colour, icon and notes as `now` has them.
fn with_looks_of(was: &ProjectState, now: &ProjectState) -> Option<mixer::Mixer> {
    let looked = was.mixer.looks().chain(now.mixer.looks()).map(|(id, _)| id);
    let others: std::collections::BTreeSet<_> = looked.filter(|id| was.mixer.look(*id) != now.mixer.look(*id)).collect();
    others.into_iter().try_fold(was.mixer.clone(), |mixer, id| {
        let mixer::Look { color, icon, notes, .. } = now.mixer.look(id);
        let actions = [
            MixerAction::SetColor { id, color },
            MixerAction::SetIcon { id, icon },
            MixerAction::SetNotes { id, notes },
        ];
        actions
            .iter()
            .try_fold(mixer, |mixer, action| mixer.apply(&was.tracks, action).ok())
    })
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

type Inputs = Vec<(TrackId, std::sync::Arc<item::PlayerPart>)>;

fn player_inputs(
    target: &ProjectState,
    tracks: &std::collections::BTreeSet<TrackId>,
    kinds: &item::ItemKinds,
    checked: &mut std::collections::HashMap<usize, (String, item::KindData, bool)>,
) -> Inputs {
    let plays = kinds
        .players()
        .map(|part| Plays {
            kind: part.kind(),
            outputs: part.outputs(),
        })
        .collect::<Vec<_>>();
    let by_track = ByTrack::new(target);
    let song = std::sync::Arc::new(item::PlayerSong {
        tempo: target.tempo.clone(),
        timebases: target.timebases.clone(),
        envelopes: strips::item_envelopes(target),
    });

    tracks
        .iter()
        .copied()
        .map(|id| {
            let pieces = super::pieces(
                target,
                (id, audio_item::KIND),
                &plays,
                kinds,
                checked,
                &super::Strikes::new(),
                by_track.on(target, id),
            );
            (
                id,
                std::sync::Arc::new(item::PlayerPart {
                    pieces,
                    song: song.clone(),
                }),
            )
        })
        .collect()
}

pub(crate) struct Anticipated {
    audition: Audition,
    folder: Option<std::path::PathBuf>,
    files: crate::freeze::Files,
    kinds: std::sync::Arc<item::ItemKinds>,
}

/// Both prepared projections were made against this folder and these
/// file choices. Generated freezes are excluded by Files::unchanged.
struct Projections {
    folder: Option<std::path::PathBuf>,
    files: crate::freeze::Files,
    before: bool,
    after: bool,
}

/// At most the two sides of one step. The authoritative Last remains
/// untouched until the document catches up or another edit arrives.
pub(super) struct Audition {
    playing_before: bool,
    pair: project::StepView,
    heard: project::StepView,
    tracks: std::collections::BTreeSet<TrackId>,
    before: Option<Inputs>,
    after: Option<Inputs>,
    projections: Option<Projections>,
}

impl crate::Engine {
    /// A completed, isolated fader or pan move takes the same work in
    /// either direction. A second undo can reach an unrelated large edit.
    #[must_use]
    pub fn single_fader_step(view: &project::StepView, direction: project::HistoryAction) -> bool {
        !view.writing
            && view.undone == (direction == project::HistoryAction::Redo)
            && view.before.items.shares(&view.after.items)
            && view.before.mixer != view.after.mixer
            && level(&mut (*view.before).clone(), &view.after).is_some()
    }

    /// A refused write cannot send a document notification.
    pub fn dismiss_step(&self) {
        let mut mix = self.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(last) = mix.previous.as_ref().filter(|last| last.preview.is_some()) {
            let project = last.original.clone();
            mix.follow(&project);
        }
    }

    /// Build only immutable inputs on the prediction worker. The active
    /// players, media windows and audio thread never see a speculative edit.
    pub fn prepare_players(&self, pair: project::StepView) {
        // Detection can still be following its own publication. Only this
        // worker waits. Take short snapshots and do all work outside the lock.
        let (folder, kinds) = {
            let mix = self.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (mix.song_folder.clone(), mix.kinds.clone())
        };
        let mut files = crate::freeze::Files::default();
        let mut heard = pair.clone();
        for side in [&mut heard.before, &mut heard.after] {
            if let Some(project) = crate::freeze::playback_for_mix(side, folder.as_deref(), &mut files) {
                *side = project.into();
            }
        }
        let Some(tracks) = audio_tracks(&heard) else { return };
        if !files.unchanged() {
            return;
        }
        let mut checked = Default::default();
        let after = player_inputs(&heard.after, &tracks, &kinds, &mut checked);
        let before = player_inputs(&heard.before, &tracks, &kinds, &mut checked);
        let workers = {
            let mix = self.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            tracks
                .iter()
                .map(|id| mix.players.get(&(*id, audio_item::KIND)).and_then(|p| p.prepare_parts()))
                .collect::<Vec<_>>()
        };
        for ((worker, (_, next)), (_, previous)) in workers.into_iter().zip(&after).zip(&before) {
            if let Some(prepare) = worker {
                prepare(next, previous);
            }
        }
        let (after, before) = (Some(after), Some(before));
        let audition = Audition {
            playing_before: false,
            projections: None,
            pair,
            heard,
            tracks,
            before,
            after,
        };
        let next = Box::new(Anticipated {
            audition,
            folder,
            kinds,
            files,
        });
        let previous = self
            .mix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .anticipated
            .replace(next);
        drop(previous);
        tracing::debug!(target:"studio::edits",phase="player inputs prepared","edit");
    }

    /// Called on the window's playback worker. Unsupported changes go
    /// through the ordinary document follow, including any routing change.
    pub fn hear_step(&self, pair: project::StepView) -> bool {
        // Only changed item schedules can be swapped. In particular a
        // fader undo must leave the mix lock free for the next fader move,
        // without resolving every supplied print before declining the swap.
        if !may_swap_players(&pair.before, &pair.after) {
            return false;
        }
        self.mix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hear_step(pair)
    }
}

fn may_swap_players(before: &ProjectState, after: &ProjectState) -> bool {
    !before.items.shares(&after.items)
}

/// Only the availability of supplied prints can affect which of these
/// players sounds. A changed freeze or a change of routing uses full follow.
fn heard_pair(last: &Last, pair: &project::StepView, folder: Option<&std::path::Path>) -> Option<project::StepView> {
    let mut heard = pair.clone();
    let Some(frozen) = &last.frozen else { return Some(heard) };
    let mut files = crate::freeze::Files::default();
    if pair.undone {
        heard.after = frozen.clone().into();
        heard.before = crate::freeze::playback_for_mix(&pair.before, folder, &mut files)?.into();
    } else {
        heard.before = frozen.clone().into();
        heard.after = crate::freeze::playback_for_mix(&pair.after, folder, &mut files)?.into();
    }
    files.unchanged().then_some(heard)
}

fn audio_tracks(pair: &project::StepView) -> Option<std::collections::BTreeSet<TrackId>> {
    let mut base = (*pair.before).clone();
    base.items = pair.after.items.clone();
    base.editing = pair.after.editing.clone();
    let changed = pair.after.items.changed_since(&pair.before.items);
    // A lighting clip that goes with one of them moves on another player.
    let hangs = |project: &ProjectState| {
        let items = project.items.all();
        items
            .iter()
            .any(|item| changed.iter().any(|id| lighting_item::goes_with(item, *id)))
    };
    if hangs(&pair.before) || hangs(&pair.after) {
        return None;
    }
    if base.automation != pair.after.automation {
        // Slices inherit their own volume, pan, mute and pitch rides.
        // These go through the same player input as the item. Preserve
        // the full follow for any other envelope or writing mode.
        use automation::Target;
        let unchanged = |address: &parameters::Address| match Target::from_address(address) {
            Some(
                Target::ItemVolume(id)
                | Target::ItemPan(id)
                | Target::ItemMute(id)
                | Target::ItemPitch(id)
                | Target::TakeVolume { item: id, .. },
            ) => changed.binary_search(&id).is_err(),
            _ => true,
        };
        if base.automation.retain_targets(unchanged) != pair.after.automation.retain_targets(unchanged) {
            return None;
        }
        base.automation = pair.after.automation.clone();
    }
    if !base.same_as(&pair.after) {
        return None;
    }
    let mut tracks = std::collections::BTreeSet::new();
    // These are the two projections selected by playback_for_mix.
    // A cut can replace the chosen piece of a supplied print without
    // changing which track is printed or which file it plays.
    let mut prints = [std::collections::BTreeMap::new(), std::collections::BTreeMap::new()];
    for id in changed.iter() {
        let old = pair.before.items.get(*id);
        let new = pair.after.items.get(*id);
        if let (Some(before), Some(after)) = (old, new)
            && crate::freeze::cache(before)
            && crate::freeze::cache(after)
        {
            let mut before = before.clone();
            let mut after = after.clone();
            before.data.remove("print_stale");
            after.data.remove("print_stale");
            if before == after {
                continue;
            }
        }
        for (side, item) in prints.iter_mut().zip([old, new]) {
            let Some(item) = item else { continue };
            if item.kind != audio_item::KIND {
                return None;
            }
            if crate::freeze::cache(item) {
                let Some(item::KindValue::Text(source)) = item.data.get(audio_item::SOURCE) else {
                    return None;
                };
                if item.muted
                    || item.data.get("supplied_print") != Some(&item::KindValue::Flag(true))
                    || side.insert(item.track, source).is_some_and(|previous| previous != source)
                {
                    return None;
                }
            }
            tracks.insert(item.track);
        }
    }
    // A split can leave one or more pieces unchanged. The changed IDs
    // alone then name the print on just one side. Both sides are already
    // filtered to the chosen recording, so any retained piece identifies it.
    if prints[0] != prints[1] {
        for (side, state) in prints.iter_mut().zip([&pair.before, &pair.after]) {
            for track in &tracks {
                if !side.contains_key(track)
                    && let Some(piece) = state.items.on(*track).find(|i| crate::freeze::cache(i))
                {
                    let Some(item::KindValue::Text(source)) = piece.data.get(audio_item::SOURCE) else {
                        return None;
                    };
                    if piece.data.get("supplied_print") != Some(&item::KindValue::Flag(true)) {
                        return None;
                    }
                    side.insert(*track, source);
                }
            }
        }
    }
    (!tracks.is_empty() && prints[0] == prints[1]).then_some(tracks)
}

impl Mix {
    fn player_change_pending(&self) -> bool {
        self.uncommitted
            || self.coming.is_some()
            || self.opening_at.is_some()
            || !self.swapped.is_empty()
            || self.loading.loading()
            || self.hears_a_part()
            || self.compared.on
            || self.chart_piano.is_some()
            || !self.clips.is_idle()
            || !self.alone.is_empty()
            || !self.remaining.pending.is_empty()
    }

    fn confirm_playing(&mut self, project: &ProjectState) -> bool {
        if self.player_change_pending() {
            return false;
        }
        let Some(last) = self.previous.as_mut() else { return false };
        let Some(active) = &last.preview else { return false };
        // The writer can finish one side while the window is already
        // auditioning the other. Honour the actual publication, keeping
        // the same two schedules only after validating its projection.
        let before = if *active.pair.before == *project {
            true
        } else if *active.pair.after == *project {
            false
        } else {
            return false;
        };
        let heard = if before { &active.heard.before } else { &active.heard.after };
        if !last.files.unchanged() || active.tracks.iter().any(|id| !self.players.contains_key(&(*id, audio_item::KIND))) {
            return false;
        }
        let (frozen, files) = if let Some(views) = &active.projections {
            if views.folder != self.song_folder || !views.files.unchanged() {
                return false;
            }
            let projected = if before { views.before } else { views.after };
            (projected.then(|| (**heard).clone()), views.files.clone())
        } else {
            let mut files = crate::freeze::Files::default();
            let frozen = crate::freeze::playback_for_mix(project, self.song_folder.as_deref(), &mut files);
            if !files.unchanged() || frozen.as_ref().unwrap_or(project) != &**heard {
                return false;
            }
            (frozen, files)
        };
        let switch = (active.playing_before != before).then(|| project::StepView {
            undone: before,
            ..active.pair.clone()
        });
        last.by_track = ByTrack::new(heard);
        last.original = project.clone();
        last.frozen = frozen;
        last.files = files;
        switch.is_none_or(|pair| self.hear_step(pair))
    }

    fn hear_step(&mut self, pair: project::StepView) -> bool {
        if self.player_change_pending() {
            return false;
        }
        let Some(last) = self.previous.as_mut() else { return false };
        if !last.files.unchanged() {
            tracing::debug!(target:"studio::edits", phase="playback fallback", reason="player state", "edit");
            return false;
        }
        let undo = pair.undone;
        if last.preview.as_ref().is_none_or(|active| {
            !std::sync::Arc::ptr_eq(&active.pair.before, &pair.before) || !std::sync::Arc::ptr_eq(&active.pair.after, &pair.after)
        }) {
            let expected = if undo { &pair.after } else { &pair.before };
            if last.original != **expected {
                tracing::debug!(target:"studio::edits", phase="playback fallback", reason="different document", "edit");
                return false;
            }
            last.preview = None;
        }
        if last.preview.is_none() {
            let (heard, tracks, before, after, projections) = if let Some(ready) = self.anticipated.take().filter(|p| {
                !undo
                    && p.folder == self.song_folder
                    && std::sync::Arc::ptr_eq(&p.kinds, &self.kinds)
                    && p.audition.pair.before == pair.before
                    && p.audition.pair.after == pair.after
                    && p.files.unchanged()
            }) {
                tracing::debug!(target:"studio::edits",phase="prepared player inputs","edit");
                let a = ready.audition;
                // playback_for_mix returns a new handle only when projected.
                let projections = Projections {
                    folder: ready.folder,
                    files: ready.files,
                    before: !std::sync::Arc::ptr_eq(&a.pair.before, &a.heard.before),
                    after: !std::sync::Arc::ptr_eq(&a.pair.after, &a.heard.after),
                };
                (a.heard, a.tracks, a.before, a.after, Some(projections))
            } else {
                let Some(heard) = heard_pair(last, &pair, self.song_folder.as_deref()) else {
                    return false;
                };
                let Some(tracks) = audio_tracks(&heard) else {
                    tracing::debug!(target:"studio::edits", phase="playback fallback", reason="owners", "edit");
                    return false;
                };
                (heard, tracks, None, None, None)
            };
            if tracks.iter().any(|id| !self.players.contains_key(&(*id, audio_item::KIND)))
                || self.players.keys().any(|(track, _)| {
                    project_graph::sampler_hits(&heard.after, *track).is_some()
                        || project_graph::sampler_hits(&heard.before, *track).is_some()
                })
            {
                tracing::debug!(target:"studio::edits", phase="playback fallback", reason="player set", "edit");
                return false;
            }
            last.preview = Some(Box::new(Audition {
                playing_before: undo,
                projections,
                pair,
                heard,
                tracks,
                before,
                after,
            }));
        }
        let preview = last.preview.as_mut().expect("installed above");
        if preview.tracks.iter().any(|id| !self.players.contains_key(&(*id, audio_item::KIND))) {
            return false;
        }
        let target = if undo {
            preview.heard.before.clone()
        } else {
            preview.heard.after.clone()
        };
        let inputs = if undo { &mut preview.before } else { &mut preview.after };
        if inputs.is_none() {
            *inputs = Some(player_inputs(&target, &preview.tracks, &self.kinds, &mut self.checked));
        }
        for (id, part) in inputs.as_ref().expect("prepared above") {
            let Some(player) = self.players.get(&(*id, audio_item::KIND)) else {
                return false;
            };
            player.follow_part(part);
            if let Some((start, _)) = self.looping {
                player.land_loop(start);
            }
        }
        preview.playing_before = undo;
        self.follow_sides(&target);
        tracing::debug!(target: "studio::edits", phase = "players updated", undo, "edit");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(previous: &mut ProjectState, now: &ProjectState) -> Option<StripId> {
        super::level(previous, now).map(|(id, _)| id)
    }

    #[test]
    fn a_stale_print_does_not_replace_its_player_but_a_mute_needs_full_follow() {
        let mut print = item::Item::new(item::ItemId(2), TrackId(2), audio_item::KIND, 0., 5.);
        print.data.insert("freeze_post_fx".into(), item::KindValue::Flag(true));
        print.data.insert("supplied_print".into(), item::KindValue::Flag(true));
        let before = ProjectState::from_parts(
            [Track::new(TrackId(1), "Kit"), Track::new(TrackId(2), "Print")],
            [
                item::Item::new(item::ItemId(1), TrackId(1), audio_item::KIND, 0., 1.),
                print.clone(),
            ],
        );
        let mut after = before.clone();
        after.items.update_one(item::ItemId(1), |item| {
            Some(item::Item {
                position: 1.,
                ..item.clone()
            })
        });
        print.data.insert("print_stale".into(), item::KindValue::Flag(true));
        after.items.restore(print.id, Some(print.clone()));
        let mut pair = project::StepView {
            before: before.into(),
            after: after.into(),
            writing: true,
            undone: false,
        };
        assert_eq!(audio_tracks(&pair), Some([TrackId(1)].into_iter().collect()));
        print.muted = true;
        std::sync::Arc::make_mut(&mut pair.after).items.restore(print.id, Some(print));
        assert_eq!(audio_tracks(&pair), None);
    }

    #[test]
    fn replacing_the_selected_piece_of_the_same_print_keeps_its_player() {
        let track = TrackId(1);
        let slice = |id, source: &str| {
            let mut item = item::Item::new(item::ItemId(id), track, audio_item::KIND, id as f64, 1.);
            for flag in ["freeze_post_fx", "supplied_print"] {
                item.data.insert(flag.into(), item::KindValue::Flag(true));
            }
            item.data.insert(audio_item::SOURCE.into(), item::KindValue::Text(source.into()));
            item
        };
        let print = |ids: core::ops::RangeInclusive<u64>, source| {
            ProjectState::from_parts([Track::new(track, "Kit")], ids.map(|n| slice(n, source)))
        };
        let mut pair = project::StepView {
            before: print(1..=3, "kit.wav").into(),
            after: print(2..=3, "kit.wav").into(),
            writing: true,
            undone: false,
        };
        assert_eq!(audio_tracks(&pair), Some([track].into_iter().collect()));
        pair.after = print(4..=10, "kit.wav").into();
        assert_eq!(audio_tracks(&pair), Some([track].into_iter().collect()));
        pair.after = print(4..=10, "other.wav").into();
        assert_eq!(audio_tracks(&pair), None);
    }

    #[test]
    fn carried_item_envelopes_can_follow_a_slice_but_track_envelopes_cannot() {
        use automation::{AutomationAction, Envelope, EnvelopeId, Target};
        let track = TrackId(1);
        let id = item::ItemId(1);
        let before = ProjectState::from_parts([Track::new(track, "Kit")], [item::Item::new(id, track, audio_item::KIND, 0., 1.)]);
        let moved = before
            .apply(&item::ItemAction::MoveItem { id, track, position: 1. }.into())
            .unwrap();
        assert!(may_swap_players(&before, &moved));
        let pair = |target: Target| project::StepView {
            before: before.clone().into(),
            after: moved
                .apply(
                    &AutomationAction::AddEnvelope {
                        envelope: Envelope::new(EnvelopeId(1), target),
                    }
                    .into(),
                )
                .unwrap()
                .into(),
            undone: false,
            writing: true,
        };
        assert_eq!(audio_tracks(&pair(Target::ItemVolume(id))), Some([track].into_iter().collect()));
        assert_eq!(audio_tracks(&pair(Target::Volume(track))), None);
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
            preview: None,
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
    fn a_name_a_scene_or_a_height_leaves_the_mix_be_and_what_sounds_doesnt() {
        use clip_grid::{ClipGridAction, SceneId};
        use project::ProjectAction;
        use track::TrackAction;
        let (kit, pad) = (TrackId(1), TrackId(2));
        let song = ProjectState::from_parts([Track::new(kit, "Kit"), Track::new(pad, "Pad")], []);
        let last = |song: &ProjectState| Last {
            preview: None,
            original: song.clone(),
            frozen: None,
            files: Default::default(),
            by_track: ByTrack::new(song),
        };
        let rename = ProjectAction::from(TrackAction::RenameTrack {
            id: kit,
            name: "Drums".into(),
        });
        let scene = ClipGridAction::AddScene {
            id: SceneId(1),
            name: String::new(),
            at: None,
        };
        let colour = MixerAction::SetColor {
            id: kit,
            color: Some(0x00ff_0000),
        };
        let quiet = [rename.clone(), scene.into(), colour.into()];
        let mut previous = last(&song);
        for action in &quiet {
            let now = previous.original.apply(action).unwrap();
            assert!(previous.unheard(&now, false), "{action:?}");
            assert!(previous.original == now, "the next edit is measured from it");
        }
        assert!(previous.unheard(&song, false), "and undone");

        // A set that mixes its stems by name hears a track's new one.
        assert!(!last(&song).unheard(&song.apply(&rename).unwrap(), true));
        let heard = [
            MixerAction::SetMute {
                id: kit.into(),
                muted: true,
            }
            .into(),
            TrackAction::MoveTrack {
                id: pad,
                to: 0,
                parent: None,
            }
            .into(),
            TrackAction::MoveTrack {
                id: pad,
                to: 1,
                parent: Some(kit),
            }
            .into(),
            TrackAction::RemoveTrack { id: pad }.into(),
        ];
        for action in heard {
            let action: ProjectAction = action;
            let now = song.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
            assert!(now != song, "{action:?} does something");
            assert!(!last(&song).unheard(&now, false), "{action:?}");
            // Together with a name too.
            assert!(!last(&song).unheard(&now.apply(&rename).unwrap(), false), "{action:?}");
        }
        // A fader moved after a name is still one fader.
        let mut previous = last(&song);
        let named = song.apply(&rename).unwrap();
        assert!(previous.unheard(&named, false));
        let moved = named.apply(&MixerAction::SetVolume { id: kit.into(), gain: 0.5 }.into()).unwrap();
        assert!(!previous.unheard(&moved, false));
        assert_eq!(previous.level(&moved), Some(kit.into()));
    }

    #[test]
    fn only_a_single_fader_skips_the_players() {
        let track = TrackId(1);
        let song = ProjectState::from_parts([Track::new(track, "Kit")], []);
        for id in [StripId::MASTER, track.into()] {
            let moved = song.apply(&MixerAction::SetVolume { id, gain: 0.5 }.into()).unwrap();
            assert!(!may_swap_players(&song, &moved));
            assert!(!may_swap_players(&moved, &song));
            use project::HistoryAction::{Redo, Undo};
            let mut view = project::StepView {
                before: song.clone().into(),
                after: moved.clone().into(),
                writing: true,
                undone: false,
            };
            assert!(!crate::Engine::single_fader_step(&view, Undo));
            view.writing = false;
            assert!(crate::Engine::single_fader_step(&view, Undo));
            assert!(!crate::Engine::single_fader_step(&view, Redo));
            view.undone = true;
            assert!(crate::Engine::single_fader_step(&view, Redo));
            assert!(!crate::Engine::single_fader_step(&view, Undo));
            let mut read = song.clone();
            assert_eq!(level(&mut read, &moved), Some(id));
            assert_eq!(level(&mut read, &song), Some(id));
            let muted = moved.apply(&MixerAction::SetMute { id, muted: true }.into()).unwrap();
            assert_eq!(level(&mut song.clone(), &muted), None);
            let both = moved.apply(&MixerAction::SetPan { id, pan: 0.25 }.into()).unwrap();
            view.after = both.clone().into();
            assert!(!crate::Engine::single_fader_step(&view, Redo));
            assert_eq!(level(&mut song.clone(), &both), None);
            assert_eq!(level(&mut moved.clone(), &both), Some(id));
        }
    }
}
