//! Applying an action to the project: the one rule every edit goes through, and what settles after it.
//!
//! Part of the project document: moved out of `lib.rs` as it was.

#[allow(unused_imports)]
use super::*;

impl ProjectState {
    /// Drop what depends on something that's gone: sends and strips of
    /// removed tracks, chains of removed tracks and items, envelopes on
    /// any of those.
    pub(crate) fn settle(mut self, before: &Tracks) -> ProjectState {
        for gone in before.all().iter().filter(|track| self.tracks.get(track.id).is_none()) {
            self.routing = self.routing.without_track(gone.id);
            self.mixer = self.mixer.without_track(gone.id);
            self.groups = self.groups.without_track(gone.id);
            self.timebases = self.timebases.clone().without_track(gone.id);
            self.editing = self.editing.without_track(gone.id);
        }
        let (tracks, items) = (&self.tracks, &self.items);
        self.effects = self.effects.with_owners(|owner| owner_is_there(owner, tracks, items));
        let automation = self.automation.retain_targets(|target| self.has_target(target));
        self.automation = automation;
        let owners: Vec<Owner> = self
            .compings
            .all()
            .iter()
            .map(|owned| owned.owner)
            .filter(|owner| !self.has_owner(*owner))
            .collect();
        self.compings.retain(|owner| !owners.contains(&owner));
        self.let_go();
        self
    }

    /// What hangs on a track, an item or an envelope that's gone goes with
    /// it: its track marks, comp holds, render-live flag, leveler or
    /// leveled item, and the automation items on the envelope.
    pub(crate) fn let_go(&mut self) {
        let gone: Vec<TrackId> = self.track_marks.tracks().map(|(track, _)| track).filter(|t| self.tracks.get(*t).is_none()).collect();
        for track in gone {
            self.track_marks = self.track_marks.without_track(track);
        }
        let tracks = &self.tracks;
        self.comp_holds.retain(|track, _| tracks.get(*track).is_some());
        self.live_tracks = self.live_tracks.retain(|track| tracks.get(track).is_some());
        let mut unlevel: Vec<LevelerAction> = Vec::new();
        for (track, leveler) in self.levelers.tracks() {
            if tracks.get(track).is_none() {
                unlevel.push(LevelerAction::RemoveLeveler { track });
                continue;
            }
            let items = leveler.items.keys().filter(|item| self.items.get(**item).is_none_or(|i| i.track != track));
            unlevel.extend(items.map(|item| LevelerAction::RemoveLeveledItem { track, item: *item }));
        }
        for action in unlevel {
            if let Ok(levelers) = self.levelers.apply(&action) {
                self.levelers = levelers;
            }
        }
        let automation = &self.automation;
        self.automation_items = self.automation_items.retain_envelopes(|envelope| automation.get(envelope).is_some());
    }

    /// The mix as it stands, for snapshots and variants.
    pub(crate) fn mix(&self) -> Mix<'_> {
        Mix {
            tracks: &self.tracks,
            mixer: &self.mixer,
            routing: &self.routing,
            effects: &self.effects,
        }
    }

    pub(crate) fn track_is_there(&self, track: TrackId) -> Result<(), ProjectError> {
        match self.tracks.get(track) {
            Some(_) => Ok(()),
            None => Err(TrackError::NoSuchTrack { id: track }.into()),
        }
    }

    /// The items a change of key pitches: those on the tracks
    /// `song_key::plan` calls pitched (not percussion, not markup).
    pub(crate) fn pitched_items(&self) -> Vec<Item> {
        let tracks: Vec<song_key::PlanTrack<TrackId>> = self
            .tracks
            .all()
            .iter()
            .map(|track| song_key::PlanTrack {
                id: track.id,
                name: track.name.clone(),
                parent: track.parent,
                is_folder: self.tracks.all().iter().any(|other| other.parent == Some(track.id)),
            })
            .collect();
        let pitched = song_key::plan(&tracks).pitched;
        self.items.all().iter().filter(|item| pitched.contains(&item.track)).cloned().collect()
    }

    /// The project after `action`, or why it's refused. Undo and redo
    /// change nothing here: they're the document's (it keeps the history).
    pub fn apply(&self, action: &ProjectAction) -> Result<ProjectState, ProjectError> {
        let mut next = self.clone();
        match action {
            ProjectAction::Track(action) => {
                next.tracks = self.tracks.apply(action)?;
                // A removed track takes its items with it.
                next.items = Items::from_items(
                    self.items
                        .all()
                        .iter()
                        .filter(|item| next.tracks.get(item.track).is_some())
                        .cloned(),
                );
                next = next.settle(&self.tracks);
                // A folder move mustn't close a loop through a send.
                next.routing.check(&next.tracks)?;
            }
            ProjectAction::Item(action) => {
                let onto = match action {
                    ItemAction::AddItem { item } => Some(item.track),
                    ItemAction::MoveItem { track, .. } => Some(*track),
                    ItemAction::RemoveItem { .. }
                    | ItemAction::TrimItem { .. }
                    | ItemAction::SplitItem { .. }
                    | ItemAction::SetRate { .. }
                    | ItemAction::SlipItem { .. }
                    | ItemAction::SetFades { .. }
                    | ItemAction::SetItemMute { .. }
                    | ItemAction::SetItemData { .. }
                    | ItemAction::SetItemLane { .. }
                    | ItemAction::SetTake { .. }
                    | ItemAction::ClearTake { .. }
                    | ItemAction::RateTake { .. }
                    | ItemAction::AddTakeMarker { .. }
                    | ItemAction::MoveTakeMarker { .. }
                    | ItemAction::RemoveTakeMarker { .. }
                    | ItemAction::SetFadeShape { .. }
                    | ItemAction::SetItemOffset { .. }
                    | ItemAction::SetItemTimebase { .. }
                    | ItemAction::SetItemRuler { .. }
                    | ItemAction::SetSnapOffset { .. }
                    | ItemAction::SetItemLock { .. }
                    | ItemAction::SetItemGroup { .. }
                    | ItemAction::SetLoopSource { .. }
                    | ItemAction::SetReverse { .. }
                    | ItemAction::SetPitch { .. }
                    | ItemAction::SetPreservePitch { .. }
                    | ItemAction::AddStretchMarker { .. }
                    | ItemAction::SetStretchMarker { .. }
                    | ItemAction::RemoveStretchMarker { .. }
                    | ItemAction::SetItemColor { .. }
                    | ItemAction::SetItemNotes { .. } => None,
                };
                if let Some(track) = onto.filter(|track| self.tracks.get(*track).is_none()) {
                    return Err(ProjectRefusal::NoTrackForItem { track }.into());
                }
                if let ItemAction::SetTake { id, take } = action {
                    self.check_take_lane(*id, take.lane)?;
                }
                next.items = self.items.apply(action)?;
                match action {
                    ItemAction::AddItem { item } => next.check_item_lanes(item.id)?,
                    ItemAction::MoveItem { id, .. } | ItemAction::SetItemLane { id, .. } => next.check_item_lanes(*id)?,
                    // The second part has the same takes.
                    ItemAction::SplitItem { id, new_id, .. } => {
                        next.compings.set(Owner::Item(*new_id), self.comping(Owner::Item(*id)));
                    }
                    _ => {}
                }
                next = next.settle(&self.tracks);
            }
            ProjectAction::Tempo(action) => {
                next.tempo = self.tempo.apply(action)?;
                // Items that keep their beats move with them.
                next.items = next.pinned_items(Some(&self.tempo));
            }
            ProjectAction::Timebase(action) => next.timebases = self.timebases.apply(&self.tracks, action)?,
            ProjectAction::Marker(action) => next.marks = self.marks.apply(action)?,
            ProjectAction::Routing(action) => {
                next.routing = self.routing.apply(&self.tracks, action)?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Mixer(action) => next.mixer = self.mixer.apply(&self.tracks, action)?,
            ProjectAction::Grouped { grouped } => {
                for action in self.groups.ganged(&self.mixer, grouped) {
                    next.mixer = next.mixer.apply(&self.tracks, &action)?;
                }
            }
            ProjectAction::Group(action) => next.groups = self.groups.apply(&self.tracks, action)?,
            ProjectAction::Snapshot(action) => {
                let (snapshots, recall) = self.snapshots.apply(action, self.mix())?;
                next.snapshots = snapshots;
                for change in recall.changes {
                    next = next.apply(&change.into())?;
                }
            }
            // An old slot action (a saved history's): run as the chain
            // change it is, refused as the chains refuse it.
            ProjectAction::Fx(action) => {
                use effect_chains::slots::{Mapped, MappingError};
                let there = |owner| owner_is_there(owner, &self.tracks, &self.items);
                next.effects = match effect_chains::slots::effects_change(&self.effects, action) {
                    Ok(Mapped::Edit(edit)) => self.effects.apply(&edit, there)?,
                    Ok(Mapped::Move(moved)) => self.effects.move_block(&moved, there)?,
                    Err(MappingError::NoSuchBlock { block }) => return Err(EffectsError::NoSuchBlock { block }.into()),
                    Err(why) => return Err(EffectsError::NotAnEffectId { text: why.to_string() }.into()),
                };
                next = next.settle(&self.tracks);
            }
            ProjectAction::Effects(action) => {
                next.effects = self.effects.apply(action, |owner| owner_is_there(owner, &self.tracks, &self.items))?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::EffectsMove(action) => {
                next.effects = self.effects.move_block(action, |owner| owner_is_there(owner, &self.tracks, &self.items))?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Automation(action) => {
                let target = match action {
                    AutomationAction::AddEnvelope { envelope } => Some(&envelope.target),
                    AutomationAction::SetEnvelopeTarget { target, .. } => Some(target),
                    _ => None,
                };
                if let Some(target) = target.filter(|target| !self.has_target(target)) {
                    return Err(ProjectRefusal::NoSuchTarget { target: target.clone() }.into());
                }
                next.automation = self.automation.apply(action)?;
                next.let_go();
            }
            ProjectAction::Lanes(action) => {
                next = self.apply_lanes(action)?;
                // A lane gone takes it out of any group track that edits between it.
                let editing = next.editing.retain_lanes(|track, lanes| next.has_edit_lanes(track, lanes));
                next.editing = editing;
            }
            ProjectAction::Editing(action) => {
                let tracks: Vec<TrackId> = match action {
                    EditingAction::AddEditGroup { group } => group.tracks.iter().map(|t| t.track).collect(),
                    EditingAction::SetGroupTracks { tracks, .. } => tracks.iter().map(|t| t.track).collect(),
                    _ => Vec::new(),
                };
                if let Some(id) = tracks.into_iter().find(|track| self.tracks.get(*track).is_none()) {
                    return Err(TrackError::NoSuchTrack { id }.into());
                }
                let lanes = match action {
                    EditingAction::AddEditGroup { group } => group.tracks.iter().filter_map(|t| Some((t.track, t.lanes?))).collect(),
                    EditingAction::SetGroupTracks { tracks, .. } => tracks.iter().filter_map(|t| Some((t.track, t.lanes?))).collect(),
                    EditingAction::SetTrackLanes {
                        track, lanes: Some(lanes), ..
                    } => alloc::vec![(*track, *lanes)],
                    _ => Vec::new(),
                };
                for (track, lanes) in lanes {
                    for lane in [lanes.source, lanes.edit] {
                        if !self.compings.has_lane(Owner::Track(track), lane) {
                            return Err(ProjectRefusal::NoSuchLane {
                                owner: Owner::Track(track),
                                lane,
                            }
                            .into());
                        }
                    }
                }
                next.editing = self.editing.apply(action)?;
            }
            // A type a fixture uses is the patch's to keep.
            ProjectAction::Fixture(action) => {
                let fixtures = self.fixtures.apply(action)?;
                self.patch.check_library(&self.fixtures, &fixtures)?;
                next.fixtures = fixtures;
            }
            ProjectAction::Patch(action) => next.patch = self.patch.apply(&self.fixtures, action)?,
            ProjectAction::Show(action) => next.show = self.show.apply(action)?,
            ProjectAction::TrackMarks(action) => {
                self.track_is_there(track_marks_track(action))?;
                next.track_marks = self.track_marks.apply(action)?;
            }
            ProjectAction::PointsOfInterest(action) => next.points_of_interest = self.points_of_interest.apply(action)?,
            // A variant's switches and an audition's end run on the mix in
            // the same step; a keep then recalls the kept mix onto it.
            ProjectAction::MixVariants(action) => {
                let outcome = self.mix_variants.apply(action, self.mix(), &self.snapshots)?;
                next.mix_variants = outcome.variants;
                for change in outcome.silent.changes {
                    next = next.apply(&change.into())?;
                }
                if let Some(put) = outcome.then {
                    let recall = mix_snapshot::recall(&put.snapshot, Some(&put.only), next.mix());
                    for change in recall.changes {
                        next = next.apply(&change.into())?;
                    }
                }
            }
            ProjectAction::CompHolds(CompHoldsAction { group, action }) => {
                self.track_is_there(*group)?;
                let holds = self.comp_holds.get(group).cloned().unwrap_or_default().apply(action)?;
                if holds == CompHolds::default() {
                    next.comp_holds.remove(group);
                } else {
                    next.comp_holds.insert(*group, holds);
                }
            }
            // A change of the song's key pitches every pitched track's
            // items by the same interval, in the same step.
            ProjectAction::SongKey(action) => {
                next.key = self.key.apply(action)?;
                if let SongKeyAction::ChangeSongKey { root, .. } = action
                    && let Some(from) = self.key.key()
                {
                    let semitones = f64::from(song_key::interval(from.root, *root));
                    for item in self.pitched_items() {
                        let pitch = ItemAction::SetPitch {
                            id: item.id,
                            semitones: item.pitch + semitones,
                        };
                        next = next.apply(&pitch.into())?;
                    }
                }
            }
            ProjectAction::SongChart(action) => next.chart = self.chart.apply(action)?,
            ProjectAction::Levelers(action) => {
                let track = match action {
                    LevelerAction::SetLeveledItem { track, leveled } => {
                        if self.items.get(leveled.item).is_none_or(|item| item.track != *track) {
                            return Err(ItemError::NoSuchItem { id: leveled.item }.into());
                        }
                        *track
                    }
                    LevelerAction::RemoveLeveledItem { track, .. }
                    | LevelerAction::SetLevelerStage { track, .. }
                    | LevelerAction::SetLevelerExpanded { track, .. }
                    | LevelerAction::RemoveLeveler { track } => *track,
                };
                self.track_is_there(track)?;
                next.levelers = self.levelers.apply(action)?;
            }
            ProjectAction::AutomationItems(action) => next.automation_items = self.automation_items.apply(&self.automation, action)?,
            ProjectAction::LiveTracks(action) => {
                let LiveTrackAction::SetTrackRenderLive { track, .. } = action;
                self.track_is_there(*track)?;
                next.live_tracks = self.live_tracks.apply(action);
            }
            ProjectAction::Takes(action) => next = self.apply_takes(action)?,
            ProjectAction::Recording(action) => next.recording = self.recording.apply(action)?,
            ProjectAction::History(_) => {}
        }
        if !matches!(action, ProjectAction::Tempo(_)) {
            next.items = next.pinned_items(None);
        }
        Ok(next)
    }

    /// The items with their places in beats as their timebases say. After
    /// a tempo edit (`was` the map before it) a beats item keeps its beats
    /// and its seconds follow ([`timebase::Placed::retime`]); after any
    /// other change its beats are pinned again from its seconds, keeping
    /// the stored ones when they're within a hair. A time item has none.
    pub(crate) fn pinned_items(&self, was: Option<&TempoMap>) -> Items {
        const SAME: f64 = 1e-9;
        let close = |a: f64, b: f64| (a - b).abs() <= SAME;
        Items::from_items(self.items.all().iter().map(|item| {
            let timebase = self.timebases.resolve(item.timebase, item.track);
            let mut item = item.clone();
            let placed = item.placed(timebase);
            match was {
                Some(was) => {
                    let pinned = Placed {
                        beats: placed.beats.or_else(|| placed.pin(was)),
                        ..placed
                    };
                    item.set_placed(&pinned.retime(&self.tempo));
                }
                None => {
                    let pin = placed.pin(&self.tempo);
                    item.beats = match (item.beats, pin) {
                        (Some(kept), Some(pin)) if close(kept.position, pin.position) && close(kept.length, pin.length) => Some(kept),
                        (_, pin) => pin,
                    };
                }
            }
            item
        }))
    }

    /// Every action in turn, as one step: all of them, or the first refusal.
    pub fn apply_all(&self, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        actions.iter().try_fold(self.clone(), |project, action| project.apply(action))
    }
}
