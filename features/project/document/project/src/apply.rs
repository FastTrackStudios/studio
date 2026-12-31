//! Applying an action to the project: the one rule every edit goes through, and what settles after it.
//!
//! Part of the project document: moved out of `lib.rs` as it was.

#[allow(unused_imports)]
use super::*;
use crate::in_beats::{InBeats, Recounted};
use crate::on_beats::{on_its_beat, on_their_beats};

impl ProjectState {
    // Check the resulting curves, including bulk edits and shared pools.
    // Changing visibility or reading a ride leaves its points alone.
    fn check_volume_writes(&self, next: &Self) -> Result<(), ProjectError> {
        for envelope in next.automation.envelopes() {
            if !self.volume_locked(&envelope.target) {
                continue;
            }
            let old = self.automation.get(envelope.id).filter(|old| old.target == envelope.target);
            let moved = |old: &automation::Envelope| {
                let parts = self.parts_of(old).zip(next.parts_of(envelope));
                parts.is_some_and(|(was, now)| now.only_moved(&was))
            };
            // A section's own level may go along with its section.
            let changed = old.is_none_or(|old| old.points != envelope.points && !moved(old));
            if changed
                || next.automation_items.on(envelope.id).any(|item| {
                    self.automation_items.item(item.id) != Some(item)
                        || self.automation_items.pool(item.pool) != next.automation_items.pool(item.pool)
                })
            {
                return Err(MixerError::Locked.into());
            }
        }
        Ok(())
    }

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
            self.effects = self.effects.without_track(gone.id);
            self.snapshots = self.snapshots.without_track(gone.id);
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
        let gone: Vec<TrackId> = self
            .track_marks
            .tracks()
            .map(|(track, _)| track)
            .filter(|t| self.tracks.get(*t).is_none())
            .collect();
        for track in gone {
            self.track_marks = self.track_marks.without_track(track);
        }
        let tracks = &self.tracks;
        self.comp_holds.retain(|track, _| tracks.get(*track).is_some());
        self.live_tracks = self.live_tracks.retain(|track| tracks.get(track).is_some());
        let items = &self.items;
        self.note_maps = self.note_maps.retain(|owner| match owner {
            note_map::MapOwner::Track(track) => tracks.get(track).is_some(),
            note_map::MapOwner::Item(item) => items.get(item).is_some(),
        });
        self.script_state = core::mem::take(&mut self.script_state).of_tracks(|track| tracks.get(track).is_some());
        self.clip_grid = core::mem::take(&mut self.clip_grid).following(|item| items.get(item).map(|item| item.track));
        // What was said stays; what it was about is gone.
        let gone: Vec<TrackId> = self.comments.tracks().filter(|track| tracks.get(*track).is_none()).collect();
        for track in gone {
            self.comments = core::mem::take(&mut self.comments).without_track(track);
        }
        let mut unlevel: Vec<LevelerAction> = Vec::new();
        for (track, leveler) in self.levelers.tracks() {
            if tracks.get(track).is_none() {
                unlevel.push(LevelerAction::RemoveLeveler { track });
                continue;
            }
            let items = leveler
                .items
                .keys()
                .filter(|item| self.items.get(**item).is_none_or(|i| i.track != track));
            unlevel.extend(items.map(|item| LevelerAction::RemoveLeveledItem { track, item: *item }));
        }
        for action in unlevel {
            if let Ok(levelers) = self.levelers.apply(&action) {
                self.levelers = levelers;
            }
        }
        let automation = &self.automation;
        self.automation_items = self
            .automation_items
            .retain_envelopes(|envelope| automation.get(envelope).is_some());
    }

    /// Without the envelopes on an effect's parameters where another runs
    /// under its number than did `before`: a parameter is a place in its
    /// effect's list, so they would drive whatever the new one has there.
    /// The slot's bypass is the slot's, whatever is in it, and stays.
    fn let_go_of_replaced(&mut self, before: &EffectChains) {
        use parameters::{Holder, ParameterId};
        let effects = &self.effects;
        let runs = |chains: &EffectChains, block: u64| chains.block(block).map(|(_, _, block)| block.kind.processor());
        let kept = self.automation.retain_targets(|target| {
            let Holder::Slot(block) = target.holder else { return true };
            target.parameter == ParameterId::Number(automation::SLOT_BYPASS) || runs(before, block) == runs(effects, block)
        });
        self.automation = kept;
    }

    /// The mix as it stands, for snapshots and variants.
    #[must_use]
    pub fn mix(&self) -> Mix<'_> {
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
        self.items
            .all()
            .iter()
            .filter(|item| pitched.contains(&item.track))
            .cloned()
            .collect()
    }

    /// An item action, changing this project: what [`ProjectState::apply`]
    /// does for one, without copying the project first. Refused, the
    /// project may be changed part way, so it's dropped (the caller holds
    /// the one from before).
    pub(crate) fn apply_item(mut self, action: &ItemAction) -> Result<ProjectState, ProjectError> {
        self.apply_item_mut(action)?;
        Ok(self)
    }

    /// What an [`ItemAction::PlaceItem`] does here (`Items::placing`), as
    /// put on another track: on the lane of the same id there, or on none
    /// when that track has no such lane (dropped on a track, it plays).
    fn landing(&self, action: &ItemAction) -> Result<Vec<ItemAction>, ProjectError> {
        let mut placed = self.items.placing(action)?;
        let ItemAction::PlaceItem { id, track, copy, position } = action else {
            return Ok(placed);
        };
        if let (Some(original), Some(ItemAction::AddItem { item })) = (self.items.get(*id), placed.first_mut()) {
            let moved = self.in_beats().moved(original, *position);
            (item.offset, item.takes) = (moved.offset, moved.takes);
        }
        let lost = self
            .items
            .get(*id)
            .filter(|item| item.track != *track)
            .and_then(|item| item.lane)
            .is_some_and(|lane| !self.compings.has_lane(Owner::Track(*track), lane));
        if lost {
            match (copy, placed.first_mut()) {
                (Some(_), Some(ItemAction::AddItem { item })) => item.lane = None,
                // Let go of its lane where it is, then moved.
                _ => placed.insert(0, ItemAction::SetItemLane { id: *id, lane: None }),
            }
        }
        Ok(placed)
    }

    /// [`ProjectState::apply_item`] on this project. Refused, it may be
    /// changed part way: only its items, which [`ProjectState::apply_mut`]
    /// puts back.
    fn apply_item_mut(&mut self, action: &ItemAction) -> Result<(), ProjectError> {
        self.check_item_edit(action)?;
        // A placing is the moves and fades it is (`Items::placing`), each
        // checked as its own.
        if let ItemAction::PlaceItem { id, track, position, copy } = action {
            let landing = self.landing(action)?;
            let mut automation = self.automation.clone();
            if let Some(was) = self.items.get(*id) {
                for ride in self.track_rides(&[automation::follow::ItemMove {
                    from_track: was.track.0,
                    span: automation::Span {
                        from: was.position,
                        to: was.end(),
                    },
                    to_track: track.0,
                    by: *position - was.position,
                    copy: copy.is_some(),
                }]) {
                    automation = automation.apply(&ride)?;
                }
            }
            for placed in landing {
                self.apply_item_mut(&placed)?;
            }
            self.automation = automation;
            return Ok(());
        }
        let onto = match action {
            ItemAction::PlaceItem { track, .. } => Some(*track),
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
            | ItemAction::RenameItem { .. }
            | ItemAction::SetItemNotes { .. } => None,
        };
        if let Some(track) = onto.filter(|track| self.tracks.get(*track).is_none()) {
            return Err(ProjectRefusal::NoTrackForItem { track }.into());
        }
        if let ItemAction::SetTake { id, take } = action {
            // A cut can retain a take without the item's comping. Save As
            // still needs to relink its media. Only its data may change.
            let data_only = self.items.get(*id).and_then(|item| item.take(take.lane)).is_some_and(|old| {
                old.offset == take.offset && old.color == take.color && old.rating == take.rating && old.markers == take.markers
            });
            if !data_only {
                self.check_take_lane(*id, take.lane)?;
            }
        }
        // Before the change: the second part of a split gets the first's takes.
        let split_takes = match action {
            ItemAction::SplitItem { id, .. } => Some(self.comping(Owner::Item(*id))),
            _ => None,
        };
        // One of these leaves every item, take and track there, so nothing
        // hangs on one that's gone (a leveler lets go of an item moved to
        // another track): no settling, which after each of an edit's
        // 20,000 moves or new pieces was most of it.
        let all_still_there = match action {
            ItemAction::MoveItem { id, track, .. } => self.items.get(*id).is_some_and(|item| item.track == *track),
            ItemAction::AddItem { .. }
            | ItemAction::SplitItem { .. }
            | ItemAction::TrimItem { .. }
            | ItemAction::SetFades { .. }
            | ItemAction::SetFadeShape { .. }
            | ItemAction::SlipItem { .. }
            | ItemAction::SetItemMute { .. }
            | ItemAction::SetItemLock { .. }
            | ItemAction::SetItemGroup { .. }
            | ItemAction::SetItemTimebase { .. }
            | ItemAction::SetItemData { .. }
            | ItemAction::SetItemLane { .. } => true,
            _ => false,
        };
        let started = match action {
            ItemAction::SplitItem { id, .. } | ItemAction::TrimItem { id, .. } => self.items.get(*id).map(|item| item.position),
            _ => None,
        };
        let length = match action {
            ItemAction::SetRate { id, .. } => self.items.get(*id).map(|item| item.length),
            _ => None,
        };
        let recounted = InBeats(&self.tempo).recounting(&mut self.items, action)?;
        match action {
            ItemAction::AddItem { item } => self.check_item_lanes(item.id)?,
            ItemAction::MoveItem { id, .. } | ItemAction::SetItemLane { id, .. } => self.check_item_lanes(*id)?,
            // The second part has the same takes.
            ItemAction::SplitItem { id, at, new_id } => {
                if let Some(takes) = split_takes {
                    self.compings.set(Owner::Item(*new_id), takes);
                }
                if let Some(started) = started {
                    self.rides_go_on(*id, *new_id, at - started)?;
                }
            }
            ItemAction::TrimItem { id, start, .. } => {
                if let Some(started) = started {
                    self.rides_stay(*id, start - started)?;
                }
            }
            ItemAction::SetRate { id, .. } => {
                let now = self.items.get(*id).map(|item| item.length);
                if let Some((was, now)) = length.zip(now) {
                    self.rides_stretch(*id, now / was)?;
                }
            }
            _ => {}
        }
        // Its takes' areas count seconds of the same content.
        for Recounted { id, scale, by } in recounted {
            let owner = Owner::Item(id);
            if let Some(takes) = self.compings.get(owner).filter(|_| (scale, by) != (1.0, 0.0)) {
                let takes = takes.retimed(|_, at| at * scale + by);
                self.compings.set(owner, takes);
            }
        }
        // An item edit leaves the tracks as they were.
        if !all_still_there {
            let tracks = self.tracks.clone();
            *self = core::mem::take(self).settle(&tracks);
        }
        let (timebases, tempo) = (&self.timebases, &self.tempo);
        for id in item_ids(action) {
            self.items.update_one(id, |item| pinned(item, None, timebases, tempo));
        }
        Ok(())
    }

    /// The rule items counted in beats go by here.
    #[must_use]
    pub fn in_beats(&self) -> InBeats<'_> {
        InBeats(&self.tempo)
    }

    // Check both sides of a move, including the fast paths used by batch cuts.
    fn check_edit_track(&self, id: TrackId) -> Result<(), ProjectError> {
        if self.tracks.get(id).is_some_and(|track| track.edit_locked) {
            return Err(TrackError::EditLocked { id }.into());
        }
        Ok(())
    }

    fn check_item_edit(&self, action: &ItemAction) -> Result<(), ProjectError> {
        match action {
            ItemAction::AddItem { item } => return self.check_edit_track(item.track),
            ItemAction::MoveItem { track, .. } | ItemAction::PlaceItem { track, .. } => self.check_edit_track(*track)?,
            _ => {}
        }
        for id in item_ids(action) {
            if let Some(item) = self.items.get(id) {
                self.check_edit_track(item.track)?;
            }
        }
        Ok(())
    }

    /// Several items taken out, what hung on them let go of once.
    fn remove_items(mut self, ids: impl Iterator<Item = item::ItemId> + Clone) -> Result<ProjectState, ProjectError> {
        for id in ids.clone() {
            if let Some(item) = self.items.get(id) {
                self.check_edit_track(item.track)?;
            }
        }
        self.items.remove_all(ids)?;
        let tracks = self.tracks.clone();
        Ok(self.settle(&tracks))
    }

    /// `action` applied to this project in place, or why it's refused, the
    /// project then as it was: what [`ProjectState::apply`] does, without
    /// copying the project for an item edit (an importer's plan of 25,000
    /// item edits, each tried on the project it builds, copied every item
    /// for each). An item edit's named items are saved first and put back
    /// on a refusal; any other action is applied to a copy.
    ///
    /// # Errors
    /// What [`ProjectState::apply`] refuses.
    pub fn apply_mut(&mut self, action: &ProjectAction) -> Result<(), ProjectError> {
        match action {
            ProjectAction::Item(item) => {
                let saved: Vec<(item::ItemId, Option<Item>)> =
                    item_ids(item).into_iter().map(|id| (id, self.items.get(id).cloned())).collect();
                // A placing refused at its fades has moved it already.
                let takes = matches!(item, ItemAction::PlaceItem { .. }).then(|| self.compings.clone());
                let refused = self.apply_item_mut(item);
                if refused.is_err() {
                    if let Some(takes) = takes {
                        self.compings = takes;
                    }
                    for (id, was) in saved {
                        self.items.restore(id, was);
                    }
                }
                refused
            }
            // One for every slice of a kit that is ridden: each in place.
            ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }) if self.has_target(&envelope.target) => {
                if self.volume_locked(&envelope.target) {
                    return Err(MixerError::Locked.into());
                }
                Ok(self.automation.add(envelope.clone())?)
            }
            // One for every hit picked and dragged: only the group changes.
            ProjectAction::Editing(EditingAction::MoveEvent { id, event, to }) => Ok(self.editing.move_event(*id, event, to)?),
            _ => {
                *self = self.apply(action)?;
                Ok(())
            }
        }
    }

    /// Why `action` is refused on a session paired with a venue, if it is:
    /// anything that would put the venue's rig back in it (a fixture type,
    /// a fixture, a group, a focus point, a binding, a position palette
    /// that's a point in the room, a protected fixture, the venue's strobe
    /// ceiling). Taking one away is never refused: that's how a copy is
    /// dropped (features/lighting/WIRING.md).
    #[must_use]
    pub fn paired_refusal(&self, action: &ProjectAction) -> Option<ProjectRefusal> {
        use palette::{Body, PaletteAction, Position};
        use patch::PatchAction as P;
        if self.show.venue.is_empty() {
            return None;
        }
        let edit_the_venue = "edit the venue's files, or pair another venue";
        let (what, how) = match action {
            ProjectAction::Fixture(fixture::FixtureAction::RemoveType { .. }) => return None,
            ProjectAction::Fixture(_) => ("a fixture type", edit_the_venue),
            ProjectAction::Patch(P::RemoveFixture { .. } | P::RemoveFixtureGroup { .. } | P::RemoveFocusPoint { .. }) => return None,
            // The patch's name: no place, no address.
            ProjectAction::Patch(P::SetVenue { .. }) => return None,
            ProjectAction::Patch(P::SetBindings { bindings }) if bindings.is_empty() => return None,
            ProjectAction::Patch(P::SetFocusPoint { .. }) => {
                ("a focus point", "patch_import.set_venue_focus_point writes it into the venue")
            }
            ProjectAction::Patch(_) => ("the patch", edit_the_venue),
            ProjectAction::Palette(PaletteAction::AddPalette { palette } | PaletteAction::ReplacePalette { palette, .. })
                if matches!(palette.body, Body::Position(Position::FocusPoint { .. })) =>
            {
                (
                    "a position palette that's a point in the room",
                    "patch_import.set_venue_focus_point writes the point into the venue; the show presses it by name",
                )
            }
            ProjectAction::Palette(PaletteAction::AddPalette { palette } | PaletteAction::ReplacePalette { palette, .. })
                if matches!(palette.body, Body::Beam(_)) =>
            {
                (
                    "a beam palette (raw fixture channels)",
                    "patch_import.set_venue_beam writes it into the venue's beams.json; the show presses it by name",
                )
            }
            ProjectAction::Safety(light_safety::SafetyAction::SetProtected { protected }) if !protected.is_empty() => {
                ("the protected fixtures", "the venue's safety.json holds them")
            }
            ProjectAction::Safety(light_safety::SafetyAction::SetMovement { movement }) if !movement.is_empty() => {
                ("where the moving heads may point", "the venue's safety.json holds it")
            }
            ProjectAction::Safety(light_safety::SafetyAction::SetVenueCeiling { .. }) => {
                ("the strobe ceiling", "the venue's safety.json holds it")
            }
            _ => return None,
        };
        Some(ProjectRefusal::Paired {
            venue: self.show.venue.clone(),
            what: what.to_string(),
            how: how.to_string(),
        })
    }

    /// The project after `action`, or why it's refused. Undo and redo
    /// change nothing here: they're the document's (it keeps the history).
    pub fn apply(&self, action: &ProjectAction) -> Result<ProjectState, ProjectError> {
        self.apply_in_batch(action, &[])
    }

    fn apply_in_batch(&self, action: &ProjectAction, batch: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        if let Some(refused) = self.paired_refusal(action) {
            return Err(refused.into());
        }
        let mut next = self.clone();
        match action {
            ProjectAction::Track(action) => {
                next.tracks = self.tracks.apply(action)?;
                // A name changes neither the track tree nor the timebase
                // of anything on it. Keep the items shared with the view.
                if matches!(
                    action,
                    track::TrackAction::RenameTrack { .. }
                        | track::TrackAction::SetTrackEditLock { .. }
                        | track::TrackAction::SetTrackType { .. }
                ) {
                    return Ok(next);
                }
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
            ProjectAction::Item(action) => next = next.apply_item(action)?,
            ProjectAction::Tempo(action) => {
                next.tempo = self.tempo.apply(action)?;
                // Whoever gives a whole map has placed what goes with it.
                let follows = !matches!(action, TempoAction::ReplaceTempoMap { .. });
                if follows && next.timebases.project.follows_beats() {
                    next.tempo = on_their_beats(&self.tempo, &next.tempo, action);
                }
                // Items that keep their beats move with them.
                next.pin_items(Some(&self.tempo));
                // A layout that replaces the map also places the track
                // automation. Retiming it again would move the rides twice.
                if follows {
                    next.automation = self
                        .automation
                        .clone()
                        .retimed(&self.tempo, &next.tempo, |envelope| self.keeps_beats(envelope));
                    next.automation_items = self.automation_items.retimed(&self.tempo, &next.tempo, |on| {
                        let envelope = self.automation.get(on);
                        envelope.is_some_and(|envelope| envelope.time == automation::EnvelopeTime::Seconds && self.keeps_beats(envelope))
                    });
                }
                next.rides_follow_the_tempo(&self.items)?;
                next.editing = next.edits_moved(&self.items);
                next.compings = next.comps_moved(self);
                if follows {
                    next.keep_on_beats(&self.tempo);
                }
                let now = next.tempo.clone();
                let on_beats = follows && next.timebases.project.follows_beats();
                next.rides_stay_on_their_sections(self, |at| if on_beats { on_its_beat(&self.tempo, &now, at) } else { at });
                if on_beats {
                    next.snapshots.keep_placed(|at| on_its_beat(&self.tempo, &now, at));
                }
                next.pin_comments(follows);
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
                for change in &recall.changes {
                    next = next.apply(&change.clone().into())?;
                }
                next.snapshot_rides(self, action, &recall)?;
                if let mix_snapshot::SnapshotAction::WriteSnapshot { id, from, to, scope, only } = action {
                    next.write_snapshot(*id, (*from, *to), scope.as_ref(), only.as_ref())?;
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
                next.let_go_of_replaced(&self.effects);
                next = next.settle(&self.tracks);
            }
            // It may move other tracks' effects and faders with its own.
            ProjectAction::Effects(EffectsAction {
                owner,
                action: signal::ChainAction::SetMacro { name, value },
            }) => next = self.turn_macro(*owner, name, *value)?,
            ProjectAction::Effects(action) => {
                next.effects = self
                    .effects
                    .apply(action, |owner| owner_is_there(owner, &self.tracks, &self.items))?;
                // Only these put another effect under a number that's there:
                // a knob turned looks at no envelope.
                if matches!(
                    action.action,
                    signal::ChainAction::ReplaceBlock { .. } | signal::ChainAction::ReplaceChain { .. }
                ) {
                    next.let_go_of_replaced(&self.effects);
                }
                next.follow_macros(&self.effects, action.owner);
                next = next.settle(&self.tracks);
            }
            ProjectAction::EffectsMove(action) => {
                next.effects = self
                    .effects
                    .move_block(action, |owner| owner_is_there(owner, &self.tracks, &self.items))?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Automation(action) => {
                let target = match action {
                    AutomationAction::AddEnvelope { envelope } => Some(&envelope.target),
                    AutomationAction::RemapEnvelope { to: target, .. }
                    | AutomationAction::CopySpan { to: target, .. }
                    | AutomationAction::Automate { address: target, .. } => Some(target),
                    _ => None,
                };
                if let Some(target) = target.filter(|target| !self.has_target(target)) {
                    return Err(ProjectRefusal::NoSuchTarget { target: target.clone() }.into());
                }
                if let AutomationAction::SetTrackMode {
                    owner: automation::ModeOwner::Track(track),
                    ..
                } = action
                    && self.tracks.get(*track).is_none()
                {
                    return Err(ProjectRefusal::NoTrackForMode { track: *track }.into());
                }
                next.automation = match action {
                    AutomationAction::AutomateBySection { by_section } => {
                        let (automation, items) = self.by_section(by_section)?;
                        next.automation_items = items;
                        automation
                    }
                    AutomationAction::BakeModulation { address, from, to, around } => {
                        let (automation, effects) = self.bake_modulation(address, (*from, *to), *around)?;
                        next.effects = effects;
                        automation
                    }
                    AutomationAction::SetOver { rides } => self.set_over(rides)?,
                    AutomationAction::CarryOver { rides } => self.carry_over(rides)?,
                    _ => self.automation.apply(action)?,
                };
                self.check_volume_writes(&next)?;
                next.let_go();
            }
            ProjectAction::Lanes(action) => {
                next = self.apply_lane_in(action, batch)?;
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
            ProjectAction::Safety(action) => next.safety = self.safety.apply(action)?,
            ProjectAction::Declared(action) => next.declared = self.declared.apply(action)?,
            ProjectAction::SeekPreroll(action) => next.seek_preroll = self.seek_preroll.apply(action)?,
            ProjectAction::MidiChase(action) => next.midi_chase = self.midi_chase.apply(action),
            ProjectAction::SongTracks(action) => next.song_tracks = self.song_tracks.apply(action)?,
            ProjectAction::Comments(action) => {
                if let CommentAction::AddComment { comment } = action
                    && let Some(track) = comment.track
                {
                    self.track_is_there(track)?;
                }
                next.comments = self.comments.apply(action)?;
                next.pin_comments(true);
            }
            ProjectAction::ScriptState(action) => {
                if let Some(track) = action.track() {
                    self.track_is_there(track)?;
                }
                next.script_state = self.script_state.apply(action)?;
            }
            ProjectAction::ClipGrid(action) => {
                next.clip_grid = self.clip_grid.apply(action, |item| self.items.get(item).map(|item| item.track))?;
            }
            ProjectAction::Palette(action) => next.show.palettes = self.show.palettes.apply(action)?,
            ProjectAction::Desk(action) => next.show.desk = self.show.desk.apply(action)?,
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
            ProjectAction::AutomationItems(action) => {
                next.automation_items = self.automation_items.apply(&self.automation, action)?;
                self.check_volume_writes(&next)?;
            }
            ProjectAction::LiveTracks(action) => {
                let LiveTrackAction::SetTrackRenderLive { track, .. } = action;
                self.track_is_there(*track)?;
                next.live_tracks = self.live_tracks.apply(action);
            }
            ProjectAction::NoteMap(action) => {
                next.note_maps = self.note_maps.apply(action, |owner| match owner {
                    note_map::MapOwner::Track(track) => self.tracks.get(track).is_some(),
                    note_map::MapOwner::Item(item) => self.items.get(item).is_some(),
                })?;
            }
            ProjectAction::Takes(action) => next = self.apply_takes(action)?,
            ProjectAction::Recording(action) => next.recording = self.recording.apply(action)?,
            // The document's own: only it has the steps.
            ProjectAction::History(_) | ProjectAction::Revert(_) => {}
        }
        // What can change where an item is pins it again: an item edit pins
        // the items it names (above), a tempo edit every item (above); a
        // track's, a timebase's, a lane's or a take's edit every item. The
        // rest leave every item where it was.
        match action {
            ProjectAction::Track(_) | ProjectAction::Timebase(_) | ProjectAction::Lanes(_) | ProjectAction::Takes(_) => {
                next.pin_items(None)
            }
            ProjectAction::Item(_)
            | ProjectAction::Tempo(_)
            | ProjectAction::Marker(_)
            | ProjectAction::Routing(_)
            | ProjectAction::Mixer(_)
            | ProjectAction::Grouped { .. }
            | ProjectAction::Group(_)
            | ProjectAction::Snapshot(_)
            | ProjectAction::Fx(_)
            | ProjectAction::Effects(_)
            | ProjectAction::EffectsMove(_)
            | ProjectAction::Automation(_)
            | ProjectAction::Recording(_)
            | ProjectAction::Editing(_)
            | ProjectAction::Fixture(_)
            | ProjectAction::Patch(_)
            | ProjectAction::Show(_)
            | ProjectAction::TrackMarks(_)
            | ProjectAction::PointsOfInterest(_)
            | ProjectAction::MixVariants(_)
            | ProjectAction::CompHolds(_)
            | ProjectAction::SongKey(_)
            | ProjectAction::SongChart(_)
            | ProjectAction::Safety(_)
            | ProjectAction::Declared(_)
            | ProjectAction::SeekPreroll(_)
            | ProjectAction::MidiChase(_)
            | ProjectAction::SongTracks(_)
            | ProjectAction::Comments(_)
            | ProjectAction::ScriptState(_)
            | ProjectAction::ClipGrid(_)
            | ProjectAction::Palette(_)
            | ProjectAction::Desk(_)
            | ProjectAction::Levelers(_)
            | ProjectAction::AutomationItems(_)
            | ProjectAction::LiveTracks(_)
            | ProjectAction::NoteMap(_)
            | ProjectAction::Revert(_)
            | ProjectAction::History(_) => {}
        }
        // A take, lane, tempo or key change can rewrite items without an
        // ItemAction. Compare by id so reordering tracks stays possible.
        if !matches!(action, ProjectAction::Item(_)) && !self.items.shares(&next.items) {
            for track in self.tracks.all().iter().filter(|t| t.edit_locked) {
                if self.items.on(track.id).any(|item| next.items.get(item.id) != Some(item))
                    || next.items.on(track.id).any(|item| self.items.get(item.id) != Some(item))
                {
                    return Err(TrackError::EditLocked { id: track.id }.into());
                }
            }
        }
        Ok(next)
    }

    /// Whether what `envelope` automates keeps its beats when the tempo
    /// changes, as the items of its track do.
    fn keeps_beats(&self, envelope: &automation::Envelope) -> bool {
        use parameters::Holder;
        let timebase = match (envelope.target.holder, self.mode_owner(&envelope.target)) {
            // Counted from the item's start, which moves by itself.
            (Holder::Item(_) | Holder::Take { .. }, _) => return false,
            (Holder::Slot(block), _) if matches!(self.effects.block(block), Some((effect_chains::Owner::Item(_), ..))) => return false,
            (_, Some(automation::ModeOwner::Track(track))) => self.timebases.resolve(None, track),
            _ => self.timebases.project,
        };
        automation::EnvelopeTime::following(timebase) == automation::EnvelopeTime::Beats
    }

    /// Pin the items to their places in beats as their timebases say. After
    /// a tempo edit (`was` the map before it) a beats item keeps its beats
    /// and its seconds follow ([`timebase::Placed::retime`]); after any
    /// other change its beats are pinned again from its seconds, keeping
    /// the stored ones when they're within a hair. A time item has none.
    pub(crate) fn pin_items(&mut self, was: Option<&TempoMap>) {
        let (timebases, tempo) = (&self.timebases, &self.tempo);
        // The same map has nothing to tell of the tempo an offset was kept at.
        let was = was.map(|was| (was, was != tempo));
        // Only an item whose place changes is copied: an edit to one item
        // (or to none) leaves the rest shared with the project before it.
        self.items.update(|item| pinned(item, was, timebases, tempo));
    }

    /// Every action in turn, as one step: all of them, or the first refusal.
    /// The project being built is this one's alone, so an item edit (most
    /// of what an import is) changes it in place rather than a copy.
    pub fn apply_all(&self, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        let removes = |action: &ProjectAction| match action {
            ProjectAction::Item(ItemAction::RemoveItem { id }) => Some(*id),
            _ => None,
        };
        fn addition(action: &ProjectAction) -> Option<&automation::Envelope> {
            match action {
                ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }) => Some(envelope),
                _ => None,
            }
        }
        // A kit alternates removals with trims and fades. Neither trim
        // nor fade can reuse a removed ID or refer to another item's
        // lanes. Clean up dangling owners once, before the next action
        // that could see them (including an add with the same ID).
        let cut = |action: &ProjectAction| {
            matches!(
                action,
                ProjectAction::Item(ItemAction::RemoveItem { .. } | ItemAction::TrimItem { .. } | ItemAction::SetFades { .. })
            )
        };
        actions
            .chunk_by(|a, b| cut(a) && cut(b) || addition(a).is_some() && addition(b).is_some())
            .try_fold(self.clone(), |project, run| match run {
                [action @ ProjectAction::Lanes(_)] => project.apply_in_batch(action, actions),
                [action] => {
                    let mut project = project;
                    project.apply_mut(action)?;
                    Ok(project)
                }
                _ if addition(&run[0]).is_some() => {
                    let mut project = project;
                    let additions = run.iter().filter_map(addition);
                    // A missing owner or a locked fader must be refused in
                    // action order, even beside another invalid envelope.
                    if run.len() >= 16
                        && additions
                            .clone()
                            .all(|e| project.has_target(&e.target) && !project.volume_locked(&e.target))
                    {
                        project.automation = project.automation.adding(additions)?;
                    } else {
                        for action in run {
                            project.apply_mut(action)?;
                        }
                    }
                    Ok(project)
                }
                _ if run.iter().all(|a| removes(a).is_some()) => project.remove_items(run.iter().filter_map(removes)),
                _ => {
                    let mut project = project;
                    let mut removed = false;
                    for action in run {
                        let ProjectAction::Item(item) = action else { unreachable!() };
                        if matches!(item, ItemAction::RemoveItem { .. }) {
                            project.check_item_edit(item)?;
                            project.items.apply_in_place(item)?;
                            removed = true;
                        } else {
                            project.apply_item_mut(item)?;
                        }
                    }
                    if removed {
                        let tracks = project.tracks.clone();
                        project = project.settle(&tracks);
                    }
                    Ok(project)
                }
            })
    }
}

/// `item` with its place brought in step ([`ProjectState::pin_items`]), or
/// none when it already is.
fn pinned(item: &Item, was: Option<(&TempoMap, bool)>, timebases: &Timebases, tempo: &TempoMap) -> Option<Item> {
    const SAME: f64 = 1e-9;
    let close = |a: f64, b: f64| (a - b).abs() <= SAME;
    let placed = item.placed(timebases.resolve(item.timebase, item.track));
    if let Some((was, changed)) = was {
        let pinned = Placed {
            beats: placed.beats.or_else(|| placed.pin(was)),
            ..placed
        };
        let retimed = pinned.retime(tempo);
        let into = item.offset != 0.0 || item.takes.iter().any(|take| take.offset != 0.0);
        let (before, now) = if changed && into && item.ruler == timebase::Ruler::Project {
            (InBeats(was).bpm_at(item.position), InBeats(tempo).bpm_at(retimed.position))
        } else {
            (1.0, 1.0)
        };
        let moved = retimed != placed || item.snap_offset > retimed.length || before != now;
        return moved.then(|| {
            let mut item = item.clone();
            item.set_placed(&retimed);
            item.on_the_same_beat(before, now);
            item
        });
    }
    let pin = placed.pin(tempo);
    let beats = match (item.beats, pin) {
        (Some(kept), Some(pin)) if close(kept.position, pin.position) && close(kept.length, pin.length) => Some(kept),
        (_, pin) => pin,
    };
    (beats != item.beats).then(|| {
        let mut item = item.clone();
        item.beats = beats;
        item
    })
}

/// The items an item action names: the one it edits, and a split's new part.
fn item_ids(action: &ItemAction) -> Vec<item::ItemId> {
    match action {
        ItemAction::AddItem { item } => alloc::vec![item.id],
        ItemAction::SplitItem { id, new_id, .. }
        | ItemAction::PlaceItem {
            id, copy: Some(new_id), ..
        } => alloc::vec![*id, *new_id],
        ItemAction::RemoveItem { id }
        | ItemAction::MoveItem { id, .. }
        | ItemAction::PlaceItem { id, copy: None, .. }
        | ItemAction::TrimItem { id, .. }
        | ItemAction::SetRate { id, .. }
        | ItemAction::SlipItem { id, .. }
        | ItemAction::SetFades { id, .. }
        | ItemAction::SetItemMute { id, .. }
        | ItemAction::SetItemData { id, .. }
        | ItemAction::SetItemLane { id, .. }
        | ItemAction::SetTake { id, .. }
        | ItemAction::ClearTake { id, .. }
        | ItemAction::RateTake { id, .. }
        | ItemAction::AddTakeMarker { id, .. }
        | ItemAction::MoveTakeMarker { id, .. }
        | ItemAction::RemoveTakeMarker { id, .. }
        | ItemAction::SetFadeShape { id, .. }
        | ItemAction::SetItemOffset { id, .. }
        | ItemAction::SetItemTimebase { id, .. }
        | ItemAction::SetItemRuler { id, .. }
        | ItemAction::SetSnapOffset { id, .. }
        | ItemAction::SetItemLock { id, .. }
        | ItemAction::SetItemGroup { id, .. }
        | ItemAction::SetLoopSource { id, .. }
        | ItemAction::SetReverse { id, .. }
        | ItemAction::SetPitch { id, .. }
        | ItemAction::SetPreservePitch { id, .. }
        | ItemAction::AddStretchMarker { id, .. }
        | ItemAction::SetStretchMarker { id, .. }
        | ItemAction::RemoveStretchMarker { id, .. }
        | ItemAction::SetItemColor { id, .. }
        | ItemAction::RenameItem { id, .. }
        | ItemAction::SetItemNotes { id, .. } => alloc::vec![*id],
    }
}
