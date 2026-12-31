//! The project as its parts ([`Parts`]): what a whole document is built from and taken apart into.
//!
//! Part of the project document: moved out of `lib.rs` as it was.

#[allow(unused_imports)]
use super::*;

/// A project as an importer or a merged document has it, before it's made
/// valid: the JSON description. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    #[serde(default)]
    pub tracks: Vec<TrackEntry>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub tempo: TempoMap,
    #[serde(default)]
    pub marks: Marks,
    #[serde(default)]
    pub sends: Vec<Send>,
    /// Tracks whose parent send is off.
    #[serde(default)]
    pub parent_send_off: Vec<TrackId>,
    /// What only the players may hear, and where.
    #[serde(default)]
    pub ears: routing::Ears,
    #[serde(default)]
    pub master: Strip,
    /// Every owner's effects as a signal chain.
    #[serde(default)]
    pub effects: Vec<OwnedChain>,
    /// The effects as slot lists, as a description written before chains
    /// holds them: read when `effects` is empty (through
    /// `effect_chains::slots::chains_of`), never written.
    #[serde(default, skip_serializing)]
    pub fx: Vec<ChainSlots>,
    #[serde(default)]
    pub envelopes: Vec<Envelope>,
    /// Each track's automation mode that isn't trim-read (and the master's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation_modes: Vec<automation::OwnedMode>,
    #[serde(default)]
    pub leave_points: bool,
    /// Each owner's lanes and comps: a track's, an item's takes.
    #[serde(default)]
    pub compings: Vec<OwnedComping>,
    #[serde(default)]
    pub recording: RecordingSettings,
    /// The mixer's settings: pan mode and law, solo mode, master outputs.
    #[serde(default)]
    pub mixing: mixer::Settings,
    #[serde(default)]
    pub groups: Groups,
    #[serde(default)]
    pub snapshots: MixSnapshots,
    /// The edit groups, each made valid against the tracks and their lanes.
    #[serde(default)]
    pub editing: Editing,
    /// The lighting fixture types, the patch and the show, each kept as
    /// its own contract keeps what it reads.
    #[serde(default)]
    pub fixtures: FixtureLibrary,
    #[serde(default)]
    pub patch: Patch,
    #[serde(default)]
    pub show: ShowDocument,
    /// The rest of the song's state, each kept as its contract keeps what
    /// it reads, against the tracks, items and envelopes there are.
    #[serde(default)]
    pub track_marks: TrackMarks,
    #[serde(default)]
    pub points_of_interest: PointsOfInterest,
    #[serde(default)]
    pub mix_variants: MixVariants,
    #[serde(default)]
    pub comp_holds: BTreeMap<TrackId, CompHolds>,
    #[serde(default)]
    pub key: SongKey,
    #[serde(default)]
    pub chart: SongChart,
    #[serde(default)]
    pub safety: SafetyRules,
    #[serde(default)]
    pub levelers: VocalLevelers,
    #[serde(default)]
    pub automation_items: AutomationItems,
    #[serde(default)]
    pub live_tracks: LiveTracks,
    /// Each kept while its track or item is there.
    #[serde(default, skip_serializing_if = "NoteMaps::is_empty")]
    pub note_maps: NoteMaps,
    #[serde(default)]
    pub declared: show::Declarations,
    #[serde(default)]
    pub seek_preroll: crate::SeekPreroll,
    #[serde(default)]
    pub midi_chase: midi_item::Chase,
    #[serde(default)]
    pub song_tracks: crate::SongTracks,
    #[serde(default)]
    pub comments: Comments,
    #[serde(default, skip_serializing_if = "script_state::ScriptState::is_empty")]
    pub script_state: script_state::ScriptState,
    #[serde(default, skip_serializing_if = "clip_grid::ClipGrid::is_empty")]
    pub clip_grid: clip_grid::ClipGrid,
    /// The items' timebase where neither they nor their track say.
    #[serde(default)]
    pub timebase: Timebase,
}

impl From<Parts> for ProjectState {
    /// The project to show and play from whatever a merged document or an
    /// importer holds: each part made valid by its own rule, against the
    /// parts it depends on. An item whose track is gone is kept, and plays
    /// nowhere until it's moved; a send, strip, chain or envelope whose
    /// owner is gone is dropped.
    fn from(mut parts: Parts) -> ProjectState {
        let items = Items::from_items(core::mem::take(&mut parts.items));
        ProjectState::from_parts_with_items(parts, items)
    }
}

impl ProjectState {
    /// [`ProjectState::from`] `parts` with its items already `items` (as
    /// [`Items::from_items`] keeps them: valid, by id), `parts.items`
    /// ignored: a reader that kept the items it read last, and changed
    /// only those that changed, has them made valid against the rest
    /// without copying the others (an item the rules leave as it is stays
    /// shared).
    #[must_use]
    pub fn from_parts_with_items(parts: Parts, items: Items) -> ProjectState {
        let strips: Vec<(TrackId, Strip)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.strip)).collect();
        let looks: Vec<(TrackId, Look)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.look.clone())).collect();
        let ports: Vec<(TrackId, TrackPorts)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.ports.clone())).collect();
        let overrides: Vec<(TrackId, Timebase)> = parts
            .tracks
            .iter()
            .filter_map(|entry| Some((entry.track.id, entry.timebase?)))
            .collect();
        let tracks = Tracks::from_tracks(parts.tracks.into_iter().map(|entry| entry.track));
        let timebases = Timebases::from_parts(parts.timebase, overrides, &tracks);
        let routing = Routing::from_parts(parts.sends, parts.parent_send_off, &tracks).with_ears(parts.ears, &tracks);
        let mixer = Mixer::from_parts(parts.master, strips, &tracks)
            .with_looks(looks, &tracks)
            .with_ports(ports, &tracks)
            .with_settings(parts.mixing, &tracks);
        let groups = Groups::from_parts(
            parts.groups.all().map(|(id, group)| (id, group.clone())),
            parts.groups.ganging,
            &tracks,
        );
        let snapshots = MixSnapshots::from_parts(
            parts.snapshots.all().map(|(id, snapshot)| (id, snapshot.clone())),
            parts.snapshots.head,
        )
        .with_safes(
            parts
                .snapshots
                .safes()
                .iter()
                .filter(|safe| match safe.strip {
                    mixer::StripId::Track(track) => tracks.get(track).is_some(),
                    mixer::StripId::Master(_) => true,
                })
                .cloned(),
        )
        .comparing(parts.snapshots.comparing);
        let there = |owner| owner_is_there(owner, &tracks, &items);
        let effects = if parts.effects.is_empty() {
            // Written with slots: each owner's slots its flat chain (a slot
            // whose effect id isn't `format:id` left out, the rest kept).
            effect_chains::slots::chains_of(&parts.fx, there)
        } else {
            EffectChains::from_parts(parts.effects, there)
        };
        let mut project = ProjectState {
            tracks,
            items,
            tempo: parts.tempo,
            marks: parts.marks,
            routing,
            mixer,
            effects,
            automation: Automation::default(),
            compings: Compings::default(),
            recording: parts.recording,
            groups,
            snapshots,
            timebases,
            editing: Editing::from_groups(parts.editing.groups().iter().cloned()),
            fixtures: FixtureLibrary::from_types(parts.fixtures.types().cloned()).0,
            // The patch and the show as their rules keep them, their role
            // bindings and library with them (each checked when it was set;
            // refused now, it's left out).
            patch: {
                let patch = Patch::from_parts(
                    parts.patch.venue.clone(),
                    parts.patch.fixtures().cloned(),
                    parts.patch.groups().to_vec(),
                    parts.patch.focus_points().to_vec(),
                );
                patch.set_bindings(parts.patch.bindings()).unwrap_or(patch)
            },
            show: {
                let show = ShowDocument::from_lists(parts.show.name, parts.show.profile, parts.show.venue, parts.show.lists);
                let mut show = show.set_library(&parts.show.library).unwrap_or(show);
                // Its palettes as their own steps keep them (one refused is left out).
                show.palettes = parts
                    .show
                    .palettes
                    .actions()
                    .iter()
                    .fold(palette::Palettes::default(), |palettes, action| {
                        palettes.apply(action).unwrap_or(palettes)
                    });
                show.desk = parts
                    .show
                    .desk
                    .actions()
                    .iter()
                    .fold(playback::Desk::default(), |desk, action| desk.apply(action).unwrap_or(desk));
                show
            },
            track_marks: TrackMarks::from_parts(parts.track_marks.tracks().map(|(track, marks)| (track, marks.clone()))),
            points_of_interest: PointsOfInterest::from_parts(parts.points_of_interest.points().to_vec()),
            mix_variants: MixVariants::from_parts(
                parts.mix_variants.all().map(|(id, group)| (id, group.clone())),
                parts.mix_variants.active,
            ),
            comp_holds: parts
                .comp_holds
                .into_iter()
                .map(|(track, holds)| (track, CompHolds::from_parts(holds.main().cloned(), holds.kept().to_vec())))
                .filter(|(_, holds)| *holds != CompHolds::default())
                .collect(),
            key: SongKey::from_changes(parts.key.changes().to_vec()),
            chart: parts.chart,
            safety: parts.safety,
            levelers: parts.levelers,
            automation_items: AutomationItems::from_parts(parts.automation_items.pools().to_vec(), parts.automation_items.items().to_vec()),
            live_tracks: LiveTracks::from_tracks(parts.live_tracks.tracks()),
            note_maps: NoteMaps::from_maps(parts.note_maps.all().map(|(owner, map)| (owner, map.clone()))),
            declared: parts.declared,
            seek_preroll: parts.seek_preroll,
            midi_chase: parts.midi_chase,
            song_tracks: parts.song_tracks,
            comments: Comments::from_parts(parts.comments.all().iter().cloned()),
            script_state: parts.script_state,
            clip_grid: parts.clip_grid,
        };
        // Somebody took the item away while somebody else put it in a slot.
        project.clip_grid = core::mem::take(&mut project.clip_grid).following(|item| project.items.get(item).map(|item| item.track));
        for owned in parts.compings {
            if project.has_owner(owned.owner) && project.compings.get(owned.owner).is_none() {
                project.compings.set(owned.owner, owned.comping);
            }
        }
        // An item on a lane its track doesn't have is on none (only such
        // an item copied: the rest stay shared).
        let compings = &project.compings;
        let lost = |item: &item::Item| item.lane.is_some_and(|lane| !compings.has_lane(Owner::Track(item.track), lane));
        if project.items.all().iter().any(lost) {
            let mut items = project.items.clone();
            items.update(|item| {
                lost(item).then(|| {
                    let mut item = item.clone();
                    item.lane = None;
                    item
                })
            });
            project.items = items;
        }
        // An edit group's tracks are tracks, its lanes their lanes.
        let gone: Vec<TrackId> = project
            .editing
            .groups()
            .iter()
            .flat_map(|group| group.tracks.iter().map(|t| t.track))
            .filter(|track| project.tracks.get(*track).is_none())
            .collect();
        for track in gone {
            project.editing = project.editing.without_track(track);
        }
        project.editing = project.editing.retain_lanes(|track, lanes| project.has_edit_lanes(track, lanes));
        project.automation =
            Automation::from_parts(parts.envelopes, parts.automation_modes.into()).retain_targets(|target| project.has_target(target));
        project.automation.leave_points = parts.leave_points;
        project.let_go();
        // A beats item's beats are the truth: its seconds follow from them
        // and the tempo map, so a tempo edit and a move merged from two
        // people come out where both say.
        let tempo = project.tempo.clone();
        project.pin_items(Some(&tempo));
        // And so is a comment's place.
        project.pin_comments(true);
        project
    }
}

impl ProjectState {
    /// The project without the items that play nowhere, their track gone
    /// (one person took a mic out while another re-cut it), and without
    /// what hangs on them: all that can be built again step by step.
    #[must_use]
    pub fn in_place(&self) -> Cow<'_, ProjectState> {
        let placed = |item: &Item| self.tracks.get(item.track).is_some();
        if self.items.all().iter().all(placed) {
            return Cow::Borrowed(self);
        }
        let mut parts = Parts::from(self.clone());
        parts.items.retain(placed);
        Cow::Owned(parts.into())
    }
}

impl From<ProjectState> for Parts {
    fn from(project: ProjectState) -> Parts {
        Parts {
            tracks: project
                .tracks
                .all()
                .iter()
                .map(|track| TrackEntry {
                    track: track.clone(),
                    strip: project.mixer.strip(track.id),
                    look: project.mixer.look(track.id),
                    ports: project.mixer.ports(track.id).clone(),
                    timebase: project.timebases.track(track.id),
                })
                .collect(),
            items: project.items.all().to_vec(),
            tempo: project.tempo,
            marks: project.marks,
            sends: project.routing.sends().to_vec(),
            parent_send_off: project.routing.parent_send_off().to_vec(),
            ears: project.routing.ears().clone(),
            master: project.mixer.master,
            effects: project.effects.chains().to_vec(),
            fx: Vec::new(),
            envelopes: project.automation.envelopes().to_vec(),
            leave_points: project.automation.leave_points,
            automation_modes: project.automation.modes().iter().collect(),
            compings: project.compings.all().to_vec(),
            recording: project.recording,
            mixing: project.mixer.settings(),
            groups: project.groups,
            snapshots: project.snapshots,
            timebase: project.timebases.project,
            editing: project.editing,
            fixtures: project.fixtures,
            patch: project.patch,
            show: project.show,
            track_marks: project.track_marks,
            points_of_interest: project.points_of_interest,
            mix_variants: project.mix_variants,
            comp_holds: project.comp_holds,
            key: project.key,
            chart: project.chart,
            safety: project.safety,
            levelers: project.levelers,
            automation_items: project.automation_items,
            live_tracks: project.live_tracks,
            note_maps: project.note_maps,
            declared: project.declared,
            seek_preroll: project.seek_preroll,
            midi_chase: project.midi_chase,
            song_tracks: project.song_tracks,
            comments: project.comments,
            script_state: project.script_state,
            clip_grid: project.clip_grid,
        }
    }
}
