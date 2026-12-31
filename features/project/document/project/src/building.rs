//! The actions that build the project as it is, and those that clear it: what a copy, a sync or a reload replays.
//!
//! Part of the project document: moved out of `lib.rs` as it was.

#[allow(unused_imports)]
use super::*;

impl ProjectState {
    /// The actions that build this project from an empty one: every track
    /// at the top level, in order, then each into its folder, the tempo
    /// map, the timebases, every item, the marks, the parent sends that are off and the
    /// sends, every strip
    /// that isn't the default, every effect, every envelope. Run as one
    /// step, it's one undo. An item whose track is gone plays nowhere, and
    /// is left out.
    pub fn building_actions(&self) -> Vec<ProjectAction> {
        self.in_place().actions_that_build()
    }

    fn actions_that_build(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        let tracks = self.tracks.all();
        actions.extend(tracks.iter().map(|track| {
            TrackAction::AddTrack {
                track: Track {
                    edit_locked: false,
                    parent: None,
                    ..track.clone()
                },
            }
            .into()
        }));
        actions.extend(
            tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| track.parent.is_some())
                .map(|(n, track)| {
                    TrackAction::MoveTrack {
                        id: track.id,
                        to: n as u32,
                        parent: track.parent,
                    }
                    .into()
                }),
        );
        let owned = |track: bool| {
            self.compings
                .all()
                .iter()
                .filter(move |owned| matches!(owned.owner, Owner::Track(_)) == track)
                .flat_map(|owned| lanes::building_actions(owned.owner, &owned.comping))
                .map(ProjectAction::Lanes)
        };
        // A track's lanes before the items on them; the tempo map before
        // the items too (an item added pins its beats on it); an item's
        // takes after it.
        actions.extend(owned(true));
        if self.tempo != TempoMap::default() {
            actions.push(
                TempoAction::ReplaceTempoMap {
                    bpm: self.tempo.bpm,
                    signature: self.tempo.signature,
                    points: self.tempo.points().to_vec(),
                }
                .into(),
            );
        }
        if self.timebases.project != Timebase::default() {
            actions.push(
                TimebaseAction::SetProjectTimebase {
                    timebase: self.timebases.project,
                }
                .into(),
            );
        }
        actions.extend(self.timebases.tracks().map(|(track, timebase)| {
            TimebaseAction::SetTrackTimebase {
                track,
                timebase: Some(timebase),
            }
            .into()
        }));
        actions.extend(
            self.items
                .all()
                .iter()
                .map(|item| ItemAction::AddItem { item: item.clone() }.into()),
        );
        actions.extend(owned(false));
        actions.extend(
            self.marks
                .markers()
                .iter()
                .map(|marker| MarkerAction::AddMarker { marker: marker.clone() }.into()),
        );
        actions.extend(
            self.marks
                .regions()
                .iter()
                .map(|region| MarkerAction::AddRegion { region: region.clone() }.into()),
        );
        actions.extend(
            self.marks
                .lanes()
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(lane, name)| {
                    MarkerAction::NameRulerLane {
                        lane: lane as u32,
                        name: name.clone(),
                    }
                    .into()
                }),
        );
        // Parent sends off first: a send may only be loop-free because one is.
        actions.extend(
            self.routing
                .parent_send_off()
                .iter()
                .map(|track| RoutingAction::SetParentSend { track: *track, on: false }.into()),
        );
        actions.extend(
            self.routing
                .sends()
                .iter()
                .map(|send| RoutingAction::AddSend { send: send.clone() }.into()),
        );
        // The players' tracks once every way out of them is as it is.
        actions.extend(self.routing.ears().outputs.iter().map(|outputs| {
            RoutingAction::SetOutputAudience {
                outputs: *outputs,
                audience: routing::Audience::Ears,
            }
            .into()
        }));
        actions.extend(
            self.routing
                .ears()
                .tracks
                .iter()
                .map(|track| RoutingAction::SetEarsOnly { track: *track, on: true }.into()),
        );
        let none = TrackPorts::default();
        actions.extend(strip_actions(
            StripId::MASTER,
            (&Strip::default(), &none),
            (&self.mixer.master, &none),
        ));
        for (track, strip) in self.mixer.strips() {
            actions.extend(strip_actions(
                track.into(),
                (&Strip::default(), &none),
                (strip, self.mixer.ports(track)),
            ));
        }
        for (id, look) in self.mixer.looks() {
            if look.color.is_some() {
                actions.push(MixerAction::SetColor { id, color: look.color }.into());
            }
            if look.icon.is_some() {
                actions.push(
                    MixerAction::SetIcon {
                        id,
                        icon: look.icon.clone(),
                    }
                    .into(),
                );
            }
            if look.notes.is_some() {
                actions.push(
                    MixerAction::SetNotes {
                        id,
                        notes: look.notes.clone(),
                    }
                    .into(),
                );
            }
            if look.hidden_in_arrangement {
                actions.push(MixerAction::SetShownInArrangement { id, shown: false }.into());
            }
            if look.hidden_in_mixer {
                actions.push(MixerAction::SetShownInMixer { id, shown: false }.into());
            }
        }
        actions.extend(
            Mixer::default()
                .settings_actions(&self.mixer.settings())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(self.groups.building_actions().into_iter().map(ProjectAction::from));
        actions.extend(self.effects.chains().iter().map(|owned| {
            EffectsAction {
                owner: owned.owner,
                action: signal::ChainAction::ReplaceChain {
                    chain: owned.chain.clone(),
                },
            }
            .into()
        }));
        actions.extend(self.automation.envelopes().iter().map(|envelope| {
            AutomationAction::AddEnvelope {
                envelope: envelope.clone(),
            }
            .into()
        }));
        if self.automation.leave_points {
            actions.push(AutomationAction::SetAutomationFollowsItems { on: false }.into());
        }
        actions.extend(self.automation.modes().iter().map(|owned| {
            AutomationAction::SetTrackMode {
                owner: owned.owner,
                mode: owned.mode,
            }
            .into()
        }));
        actions.extend(
            RecordingSettings::default()
                .actions_to(&self.recording)
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(self.snapshots.building_actions().into_iter().map(ProjectAction::from));
        // Edit groups last: their tracks and their tracks' lanes are there by then.
        actions.extend(
            self.editing
                .groups()
                .iter()
                .map(|group| EditingAction::AddEditGroup { group: group.clone() }.into()),
        );
        actions.extend(self.lighting_building_actions());
        actions.extend(self.extras_building_actions());
        // Restore rides before protecting their faders.
        actions.sort_by_key(|a| matches!(a, ProjectAction::Mixer(MixerAction::SetVolumeLocked { locked: true, .. })));
        // The venue it's paired with, last: a text an older Studio wrote
        // holding a copy of the venue as well builds whole, then pairs, and
        // opening drops the copy (features/lighting/WIRING.md).
        if !self.show.venue.is_empty() {
            actions.push(
                ShowAction::SetShowVenue {
                    venue: self.show.venue.clone(),
                }
                .into(),
            );
        }
        actions.extend(
            tracks
                .iter()
                .filter(|t| t.edit_locked)
                .map(|t| ProjectAction::from(TrackAction::SetTrackEditLock { id: t.id, locked: true })),
        );
        actions
    }

    /// Track marks, points, variants, comp holds, the key, the chart, the
    /// levelers, automation items and render-live tracks, from nothing (a
    /// leveler with no leveled item has no action that makes it alone).
    pub(crate) fn extras_building_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        for (track, marks) in self.track_marks.tracks() {
            for region in &marks.regions {
                actions.push(
                    TrackMarkAction::AddTrackRegion {
                        track,
                        region: region.clone(),
                    }
                    .into(),
                );
            }
            for marker in &marks.markers {
                actions.push(
                    TrackMarkAction::AddTrackMarker {
                        track,
                        marker: marker.clone(),
                    }
                    .into(),
                );
            }
        }
        actions.extend(
            self.points_of_interest
                .points()
                .iter()
                .map(|point| PointOfInterestAction::AddPointOfInterest { point: point.clone() }.into()),
        );
        actions.extend(self.mix_variants.building_actions().into_iter().map(ProjectAction::from));
        for (group, holds) in &self.comp_holds {
            if let Some(take) = holds.main() {
                let action = CompHoldAction::SetMainTake { take: Some(take.clone()) };
                actions.push(CompHoldsAction { group: *group, action }.into());
            }
            for kept in holds.kept() {
                let action = CompHoldAction::KeepCompStretch {
                    start: kept.start,
                    end: kept.end,
                    take: kept.take.clone(),
                };
                actions.push(CompHoldsAction { group: *group, action }.into());
            }
        }
        actions.extend(
            self.key
                .changes()
                .iter()
                .map(|change| SongKeyAction::SetKeyChange { change: *change }.into()),
        );
        if let Some(text) = &self.chart.text {
            actions.push(SongChartAction::SetChart { text: text.clone() }.into());
        }
        if let Some(document) = &self.chart.document {
            let document = document.clone();
            actions.push(SongChartAction::SetDocument { document }.into());
        }
        actions.extend(self.safety.actions().into_iter().map(ProjectAction::from));
        actions.extend(self.declared.actions().into_iter().map(ProjectAction::from));
        actions.extend(
            crate::SeekPreroll::default()
                .actions_to(&self.seek_preroll)
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(midi_item::Chase::default().actions_to(&self.midi_chase).map(ProjectAction::from));
        actions.extend(crate::SongTracks::default().action_to(&self.song_tracks).map(ProjectAction::from));
        actions.extend(Comments::default().actions_to(&self.comments).into_iter().map(ProjectAction::from));
        actions.extend(
            script_state::ScriptState::default()
                .actions_to(&self.script_state)
                .into_iter()
                .map(ProjectAction::from),
        );
        let clips = clip_grid::ClipGrid::default().actions_to(&self.clip_grid);
        actions.extend(clips.into_iter().map(ProjectAction::from));
        actions.extend(self.show.palettes.actions().into_iter().map(ProjectAction::from));
        actions.extend(self.show.desk.actions().into_iter().map(ProjectAction::from));
        for (track, leveler) in self.levelers.tracks() {
            actions.extend(leveler.items.values().map(|leveled| {
                LevelerAction::SetLeveledItem {
                    track,
                    leveled: leveled.clone(),
                }
                .into()
            }));
            for stage in vocal_leveling::Stage::ALL {
                let dial = *leveler.dials.get(stage);
                if dial != vocal_leveling::Dial::default() {
                    let (on, amount_percent) = (Some(dial.on), Some(dial.amount_percent));
                    actions.push(
                        LevelerAction::SetLevelerStage {
                            track,
                            stage: Some(stage),
                            on,
                            amount_percent,
                        }
                        .into(),
                    );
                }
            }
            if leveler.expanded {
                actions.push(LevelerAction::SetLevelerExpanded { track, expanded: true }.into());
            }
        }
        actions.extend(
            self.automation_items
                .pools()
                .iter()
                .map(|pool| AutomationItemAction::AddPool { pool: pool.clone() }.into()),
        );
        actions.extend(
            self.automation_items
                .items()
                .iter()
                .map(|item| AutomationItemAction::AddAutomationItem { item: *item }.into()),
        );
        actions.extend(
            self.live_tracks
                .tracks()
                .map(|track| LiveTrackAction::SetTrackRenderLive { track, live: true }.into()),
        );
        actions.extend(
            self.note_maps
                .all()
                .map(|(owner, map)| NoteMapAction::SetNoteNames { owner, map: map.clone() }.into()),
        );
        actions
    }

    /// The same, taken away.
    pub(crate) fn extras_clearing_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        actions.extend(self.track_marks.tracks().map(|(track, marks)| {
            let ids = marks
                .regions
                .iter()
                .map(|r| r.id)
                .chain(marks.markers.iter().map(|m| m.id))
                .collect();
            TrackMarkAction::RemoveTrackMarks { track, ids }.into()
        }));
        let points = self.points_of_interest.points().iter().map(|point| point.id).collect::<Vec<_>>();
        if !points.is_empty() {
            actions.push(PointOfInterestAction::RemovePointsOfInterest { ids: points }.into());
        }
        actions.extend(self.mix_variants.all().map(|(id, _)| {
            MixVariantAction::EndMixVariants {
                group: Some(id),
                drop: true,
            }
            .into()
        }));
        for (group, holds) in &self.comp_holds {
            for kept in holds.kept() {
                let action = CompHoldAction::ReleaseCompStretch {
                    start: kept.start,
                    end: kept.end,
                };
                actions.push(CompHoldsAction { group: *group, action }.into());
            }
            if holds.main().is_some() {
                actions.push(
                    CompHoldsAction {
                        group: *group,
                        action: CompHoldAction::SetMainTake { take: None },
                    }
                    .into(),
                );
            }
        }
        actions.extend(
            self.key
                .changes()
                .iter()
                .map(|change| SongKeyAction::RemoveKeyChange { at: change.at }.into()),
        );
        if self.chart.text.is_some() || self.chart.document.is_some() {
            actions.push(SongChartAction::ClearChart.into());
        }
        actions.extend(
            self.safety
                .actions_to(&light_safety::SafetyRules::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.declared
                .actions_to(&show::Declarations::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.seek_preroll
                .actions_to(&crate::SeekPreroll::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(self.midi_chase.actions_to(&midi_item::Chase::default()).map(ProjectAction::from));
        actions.extend(self.song_tracks.action_to(&crate::SongTracks::default()).map(ProjectAction::from));
        actions.extend(self.comments.actions_to(&Comments::default()).into_iter().map(ProjectAction::from));
        actions.extend(
            self.script_state
                .actions_to(&script_state::ScriptState::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        let clips = self.clip_grid.actions_to(&clip_grid::ClipGrid::default());
        actions.extend(clips.into_iter().map(ProjectAction::from));
        actions.extend(
            self.show
                .desk
                .actions_to(&playback::Desk::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.show
                .palettes
                .actions_to(&palette::Palettes::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.levelers
                .tracks()
                .map(|(track, _)| LevelerAction::RemoveLeveler { track }.into()),
        );
        actions.extend(
            self.automation_items
                .items()
                .iter()
                .map(|item| AutomationItemAction::RemoveAutomationItem { id: item.id }.into()),
        );
        actions.extend(
            self.automation_items
                .pools()
                .iter()
                .map(|pool| AutomationItemAction::RemovePool { pool: pool.id }.into()),
        );
        actions.extend(
            self.live_tracks
                .tracks()
                .map(|track| LiveTrackAction::SetTrackRenderLive { track, live: false }.into()),
        );
        actions.extend(
            self.note_maps
                .all()
                .map(|(owner, _)| NoteMapAction::ClearNoteNames { owner }.into()),
        );
        actions
    }

    /// The actions that make `patch` and its fixture types (`fixtures`)
    /// this project's rig in place of the one it has (#927's import): its
    /// fixtures, groups, focus points and role bindings out, every fixture
    /// type out, then the new ones in as the building actions put them.
    /// The show, its items and everything else stay.
    pub fn rig_actions(&self, fixtures: &fixture::FixtureLibrary, patch: &patch::Patch) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        if !self.patch.bindings().is_empty() {
            actions.push(
                PatchAction::SetBindings {
                    bindings: patch::Bindings::default(),
                }
                .into(),
            );
        }
        actions.extend(
            self.patch
                .fixtures()
                .map(|p| PatchAction::RemoveFixture { chan: p.fixture.chan }.into()),
        );
        actions.extend(
            self.patch
                .groups()
                .iter()
                .map(|g| PatchAction::RemoveFixtureGroup { name: g.name.clone() }.into()),
        );
        actions.extend(
            self.patch
                .focus_points()
                .iter()
                .map(|p| PatchAction::RemoveFocusPoint { name: p.name.clone() }.into()),
        );
        actions.extend(
            self.fixtures
                .types()
                .map(|t| FixtureAction::RemoveType { name: t.name.clone() }.into()),
        );
        if patch.venue.is_empty() && !self.patch.venue.is_empty() {
            actions.push(PatchAction::SetVenue { venue: String::new() }.into());
        }
        actions.extend(rig_building_actions(fixtures, patch));
        actions
    }

    /// The actions that give this project `source`'s lighting (#1149, a
    /// set lit as one): the venue it's paired with, its rig (fixture types
    /// and patch, as [`rig_actions`](Self::rig_actions) puts them: none for
    /// a paired one), its safety rules,
    /// its palettes and its desk; nothing for what's already the same. The
    /// lighting items, cue lists and library stay this project's own.
    #[must_use]
    pub fn lighting_actions_from(&self, source: &ProjectState) -> Vec<ProjectAction> {
        let mut actions = Vec::new();
        if self.patch != source.patch || self.fixtures != source.fixtures {
            actions.extend(self.rig_actions(&source.fixtures, &source.patch));
        }
        // The venue it's paired with (features/lighting/WIRING.md).
        if self.show.venue != source.show.venue {
            actions.push(
                ShowAction::SetShowVenue {
                    venue: source.show.venue.clone(),
                }
                .into(),
            );
        }
        actions.extend(self.safety.actions_to(&source.safety).into_iter().map(ProjectAction::Safety));
        actions.extend(
            self.show
                .palettes
                .actions_to(&source.show.palettes)
                .into_iter()
                .map(ProjectAction::Palette),
        );
        actions.extend(self.show.desk.actions_to(&source.show.desk).into_iter().map(ProjectAction::Desk));
        actions
    }

    /// The fixture types, the patch and the show, from nothing. A fixture
    /// is added unpatched and then given its addresses, forced: a patch
    /// may hold a conflict (reported), which only `force` makes again.
    pub(crate) fn lighting_building_actions(&self) -> Vec<ProjectAction> {
        let mut actions = rig_building_actions(&self.fixtures, &self.patch);
        let show = &self.show;
        if !show.library.is_empty() {
            actions.push(
                ShowAction::SetLibrary {
                    library: show.library.clone(),
                }
                .into(),
            );
        }
        if !show.name.is_empty() {
            actions.push(ShowAction::RenameShow { name: show.name.clone() }.into());
        }
        if !show.profile.is_empty() {
            actions.push(
                ShowAction::SetProfile {
                    profile: show.profile.clone(),
                }
                .into(),
            );
        }
        for list in &show.lists {
            actions.extend(list_building_actions(list));
        }
        actions
    }

    /// The actions that empty this project: every envelope, effect, send,
    /// mark and item, every track (those inside folders before their
    /// folders), and the tempo map and the master back as a new song has
    /// them. Opening a project runs these and its building actions as one
    /// step, so it's one undo.
    pub fn clearing_actions(&self) -> Vec<ProjectAction> {
        // A compare is ended first: what goes is what the song has then.
        if let Some((id, _)) = &self.snapshots.comparing {
            let end = ProjectAction::from(SnapshotAction::CompareSnapshot { id: *id });
            if let Ok(ended) = self.apply(&end) {
                return core::iter::once(end).chain(ended.clearing_actions()).collect();
            }
        }
        let mut actions: Vec<ProjectAction> = self
            .tracks
            .all()
            .iter()
            .filter(|t| t.edit_locked)
            .map(|t| TrackAction::SetTrackEditLock { id: t.id, locked: false }.into())
            .collect();
        let ears = self.routing.ears();
        actions.extend(
            ears.tracks
                .iter()
                .map(|track| RoutingAction::SetEarsOnly { track: *track, on: false }.into()),
        );
        actions.extend(ears.outputs.iter().map(|outputs| {
            RoutingAction::SetOutputAudience {
                outputs: *outputs,
                audience: routing::Audience::House,
            }
            .into()
        }));
        actions.extend(self.extras_clearing_actions());
        actions.extend(self.snapshots.all().map(|(id, _)| SnapshotAction::DeleteSnapshot { id }.into()));
        if !self.snapshots.safes().is_empty() {
            actions.push(
                SnapshotAction::SetRecallSafe {
                    strips: self.snapshots.safes().iter().map(|safe| safe.strip).collect(),
                    only: Default::default(),
                }
                .into(),
            );
        }
        actions.extend(self.show.lists.iter().map(|list| ShowAction::RemoveList { list: list.id }.into()));
        if !self.show.library.is_empty() {
            actions.push(
                ShowAction::SetLibrary {
                    library: show::Library::default(),
                }
                .into(),
            );
        }
        if !self.patch.bindings().is_empty() {
            actions.push(
                PatchAction::SetBindings {
                    bindings: patch::Bindings::default(),
                }
                .into(),
            );
        }
        for (empty, action) in [
            (self.show.name.is_empty(), ShowAction::RenameShow { name: String::new() }),
            (self.show.profile.is_empty(), ShowAction::SetProfile { profile: String::new() }),
            (self.show.venue.is_empty(), ShowAction::SetShowVenue { venue: String::new() }),
        ] {
            if !empty {
                actions.push(action.into());
            }
        }
        actions.extend(
            self.patch
                .fixtures()
                .map(|p| PatchAction::RemoveFixture { chan: p.fixture.chan }.into()),
        );
        actions.extend(
            self.patch
                .groups()
                .iter()
                .map(|g| PatchAction::RemoveFixtureGroup { name: g.name.clone() }.into()),
        );
        actions.extend(
            self.patch
                .focus_points()
                .iter()
                .map(|p| PatchAction::RemoveFocusPoint { name: p.name.clone() }.into()),
        );
        if !self.patch.venue.is_empty() {
            actions.push(PatchAction::SetVenue { venue: String::new() }.into());
        }
        actions.extend(
            self.fixtures
                .types()
                .map(|t| FixtureAction::RemoveType { name: t.name.clone() }.into()),
        );
        actions.extend(
            self.editing
                .groups()
                .iter()
                .map(|group| EditingAction::RemoveEditGroup { id: group.id }.into()),
        );
        actions.extend(self.groups.all().map(|(id, _)| GroupAction::DeleteGroup { id }.into()));
        if !self.groups.ganging {
            actions.push(GroupAction::SetGanging { on: true }.into());
        }
        actions.extend(
            self.automation
                .envelopes()
                .iter()
                .map(|envelope| AutomationAction::RemoveEnvelope { id: envelope.id }.into()),
        );
        if self.automation.leave_points {
            actions.push(AutomationAction::SetAutomationFollowsItems { on: true }.into());
        }
        actions.extend(self.automation.modes().iter().map(|owned| {
            AutomationAction::SetTrackMode {
                owner: owned.owner,
                mode: automation::Mode::TrimRead,
            }
            .into()
        }));
        actions.extend(self.effects.chains().iter().map(|owned| {
            EffectsAction {
                owner: owned.owner,
                action: signal::ChainAction::ReplaceChain {
                    chain: effect_chains::new_chain(owned.owner),
                },
            }
            .into()
        }));
        actions.extend(
            self.routing
                .sends()
                .iter()
                .map(|send| RoutingAction::RemoveSend { id: send.id }.into()),
        );
        actions.extend(
            self.marks
                .markers()
                .iter()
                .map(|marker| MarkerAction::RemoveMarker { id: marker.id }.into()),
        );
        actions.extend(
            self.marks
                .regions()
                .iter()
                .map(|region| MarkerAction::RemoveRegion { id: region.id }.into()),
        );
        actions.extend((0..self.marks.lanes().len()).map(|lane| {
            MarkerAction::NameRulerLane {
                lane: lane as u32,
                name: String::new(),
            }
            .into()
        }));
        actions.extend(self.items.all().iter().map(|item| ItemAction::RemoveItem { id: item.id }.into()));
        let mut left: Vec<&Track> = self.tracks.all().iter().collect();
        while !left.is_empty() {
            let (leaves, folders): (Vec<&Track>, Vec<&Track>) = left
                .iter()
                .partition(|track| !left.iter().any(|other| other.parent == Some(track.id)));
            // Folders are a tree (`Tracks` keeps them one), so each round has a leaf.
            assert!(!leaves.is_empty(), "folders form a tree");
            actions.extend(
                leaves
                    .iter()
                    .map(|track| ProjectAction::from(TrackAction::RemoveTrack { id: track.id })),
            );
            left = folders;
        }
        if self.tempo != TempoMap::default() {
            let new = TempoMap::default();
            actions.push(
                TempoAction::ReplaceTempoMap {
                    bpm: new.bpm,
                    signature: new.signature,
                    points: Vec::new(),
                }
                .into(),
            );
        }
        let none = TrackPorts::default();
        actions.extend(strip_actions(
            StripId::MASTER,
            (&self.mixer.master, &none),
            (&Strip::default(), &none),
        ));
        actions.extend(
            self.recording
                .actions_to(&RecordingSettings::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.mixer
                .settings_actions(&mixer::Settings::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        if self.timebases.project != Timebase::default() {
            actions.push(
                TimebaseAction::SetProjectTimebase {
                    timebase: Timebase::default(),
                }
                .into(),
            );
        }
        actions
    }
}

/// The mixer actions that take a strip from `from` to `to`, one per field
/// that differs. A track's arm, monitoring and input only for a track, its
/// MIDI ports (the second of each pair) with the input and output they're
/// beside.
pub fn strip_actions(id: StripId, (from, from_ports): (&Strip, &TrackPorts), (to, to_ports): (&Strip, &TrackPorts)) -> Vec<ProjectAction> {
    let mut actions: Vec<MixerAction> = Vec::new();
    actions.extend(mixer::restore_volume(id, from.fader(), to.fader()));
    if from.pan != to.pan {
        actions.push(MixerAction::SetPan { id, pan: to.pan });
    }
    if from.muted != to.muted {
        actions.push(MixerAction::SetMute { id, muted: to.muted });
    }
    if from.inverted != to.inverted {
        actions.push(MixerAction::SetPolarity { id, inverted: to.inverted });
    }
    if from.width != to.width {
        actions.push(MixerAction::SetWidth { id, width: to.width });
    }
    if from.pan_mode != to.pan_mode {
        actions.push(MixerAction::SetPanMode { id, mode: to.pan_mode });
    }
    if from.pan_law != to.pan_law {
        actions.push(MixerAction::SetPanLaw { id, law: to.pan_law });
    }
    if from.dual != to.dual {
        actions.push(MixerAction::SetDualPan {
            id,
            left: to.dual.left,
            right: to.dual.right,
        });
    }
    if let StripId::Track(track) = id {
        if from.trim != to.trim {
            actions.push(MixerAction::SetTrim { id: track, db: to.trim });
        }
        if from.solo_safe != to.solo_safe {
            actions.push(MixerAction::SetSoloSafe {
                id: track,
                safe: to.solo_safe,
            });
        }
        if from.parent_offset != to.parent_offset {
            actions.push(MixerAction::SetParentOffset {
                id: track,
                offset: to.parent_offset,
            });
        }
        if from.soloed != to.soloed {
            actions.push(MixerAction::SetSolo {
                id: track,
                soloed: to.soloed,
            });
        }
        if from.armed != to.armed {
            actions.push(MixerAction::SetRecordArm {
                id: track,
                armed: to.armed,
            });
        }
        if from.monitoring != to.monitoring {
            actions.push(MixerAction::SetMonitoring {
                id: track,
                monitoring: to.monitoring,
            });
        }
        if from.record != to.record {
            actions.push(MixerAction::SetRecord {
                id: track,
                record: to.record,
            });
        }
        if from.input != to.input || from_ports.input != to_ports.input {
            actions.push(MixerAction::SetInput {
                id: track,
                input: to.input,
                port: to_ports.input.clone(),
            });
        }
        if from.midi_output != to.midi_output || from_ports.output != to_ports.output {
            actions.push(MixerAction::SetMidiOutput {
                id: track,
                output: to.midi_output,
                port: to_ports.output.clone(),
            });
        }
    }
    actions.into_iter().map(ProjectAction::from).collect()
}

/// A cue list from nothing: added, its playback and triggers set, its
/// cues put in whole (`replace_cues` takes any cue `add_cue` does, numbers
/// as they are).
pub fn list_building_actions(list: &CueList) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = alloc::vec![
        ShowAction::AddList {
            list: list.id,
            name: list.name.clone(),
        }
        .into()
    ];
    if list.wrap || !list.restart.is_first() {
        actions.push(
            ShowAction::SetListPlayback {
                list: list.id,
                wrap: list.wrap,
                restart: list.restart,
            }
            .into(),
        );
    }
    if !list.triggers.is_empty() {
        actions.push(
            ShowAction::SetTriggers {
                list: list.id,
                triggers: list.triggers.clone(),
            }
            .into(),
        );
    }
    if !list.cues.is_empty() {
        actions.push(
            ShowAction::ReplaceCues {
                list: list.id,
                cues: list.cues.clone(),
            }
            .into(),
        );
    }
    actions
}

/// The fixture types and the patch, from nothing. A fixture is added
/// unpatched and then given its addresses, forced: a patch may hold a
/// conflict (reported), which only `force` makes again.
fn rig_building_actions(fixtures: &fixture::FixtureLibrary, patch: &patch::Patch) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = Vec::new();
    actions.extend(fixtures.types().map(|t| FixtureAction::AddType { fixture_type: t.clone() }.into()));
    if !patch.venue.is_empty() {
        actions.push(
            PatchAction::SetVenue {
                venue: patch.venue.clone(),
            }
            .into(),
        );
    }
    for patched in patch.fixtures() {
        let chan = patched.fixture.chan;
        actions.push(
            PatchAction::AddFixture {
                fixture: patched.fixture.clone(),
                address: None,
                force: true,
            }
            .into(),
        );
        if !patched.addresses.is_empty() {
            let addresses = patched.addresses.clone();
            actions.push(
                PatchAction::SetAddresses {
                    chan,
                    addresses,
                    force: true,
                }
                .into(),
            );
        }
        if patched.placement.is_some() {
            let placement = patched.placement.clone();
            actions.push(PatchAction::SetPlacement { chan, placement }.into());
        }
        if !patched.label.is_empty() {
            actions.push(
                PatchAction::SetLabel {
                    chan,
                    label: patched.label.clone(),
                }
                .into(),
            );
        }
        if !patched.gel.is_empty() {
            actions.push(
                PatchAction::SetGel {
                    chan,
                    gel: patched.gel.clone(),
                }
                .into(),
            );
        }
        if patched.cell.is_some() {
            actions.push(PatchAction::SetCell { chan, cell: patched.cell }.into());
        }
        if !patched.tags.is_empty() {
            actions.push(
                PatchAction::SetTags {
                    chan,
                    tags: patched.tags.clone(),
                }
                .into(),
            );
        }
    }
    actions.extend(
        patch
            .groups()
            .iter()
            .map(|group| PatchAction::AddFixtureGroup { group: group.clone() }.into()),
    );
    actions.extend(
        patch
            .focus_points()
            .iter()
            .map(|point| PatchAction::SetFocusPoint { point: point.clone() }.into()),
    );
    if !patch.bindings().is_empty() {
        actions.push(
            PatchAction::SetBindings {
                bindings: patch.bindings().clone(),
            }
            .into(),
        );
    }
    actions
}
