//! Lighting: the cue list by hand, the lights now, and where DMX goes.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s lighting actions (its arms, as they were).
    pub(crate) fn run_lighting(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The cue list by hand: the cue the show's rule takes, played
            // over every lighting item from the next frame.
            Action::Hand(hand) => {
                // One at a time: two GOs are two.
                let _one = self.going.lock().unwrap_or_else(PoisonError::into_inner);
                // The show open is the next song's already, the lights the last
                // one's: a GO meant for them would light the next song's cue.
                let lighting = {
                    use transport::Transport as _;
                    let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
                    mix.lighting.landed(self.transport.now());
                    mix.lighting.clone()
                };
                if lighting.landing() != 0 && *hand != show::HandAction::Release {
                    return Err(show::HandError::SongComing.into());
                }
                let next = self.project.state().show.hand(lighting.hand(), *hand).map_err(Refusal::from)?;
                lighting.take_hand(next);
                // Lit though the transport has stopped, as a press is.
                self.tell_hands(&lighting);
                Ok(answer(serde_json::to_value(next)))
            }
            // The effect library (features/lighting/effects/WIRING.md):
            // its files, not the project, so no undo step. A write plays
            // from the next frame.
            Action::EffectLibrary(asked) => {
                use effect_library::EffectLibrary as _;
                let library = self.mix.lock().unwrap_or_else(PoisonError::into_inner).effect_library.clone();
                let Some(library) = library else {
                    return Err(Refusal::Action(actions::ActionError::NotServed {
                        name: action.name().to_string(),
                    }));
                };
                let answered = library.execute(asked).map_err(Refusal::EffectLibrary)?;
                if asked.writes() {
                    self.effect_library_changed();
                }
                Ok(answer(serde_json::to_value(answered)))
            }
            // Blind: the wire parked on the frame going out now (the room
            // holds it), everything else live; off, back over a crossfade.
            // Held by the engine, never saved: every start is live.
            Action::DmxOutput(dmx_out::OutputAction::SetBlind { on }) => {
                let parked = on.then(|| self.dmx.going_out(self.lights.lights()).unwrap_or_default());
                self.dmx.blind(parked);
                tracing::info!(dmx.blind = *on, "dmx output blind");
                Ok(answer(Ok(serde_json::json!({ "blind": self.dmx.blinded().is_some() }))))
            }
            // Where the lights go out (WIRING.md 2): refused as not served
            // when no DMX output is configured.
            Action::DmxOutput(output) => match self.dmx_out() {
                Some(out) => {
                    use dmx_out::DmxOut as _;
                    out.execute(output.clone()).map(|()| None).map_err(Refusal::from)
                }
                None => Err(Refusal::Action(actions::ActionError::NotServed {
                    name: action.name().to_string(),
                })),
            },
            Action::DmxOutputRead(read) => match (self.dmx_out(), read) {
                (Some(out), dmx_out::OutputRead::ListOutputs) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.outputs())))
                }
                (Some(out), dmx_out::OutputRead::OutputStatus) => {
                    use dmx_out::DmxOut as _;
                    let mut status = out.status();
                    status.blind = self.dmx.blinded().is_some();
                    Ok(answer(serde_json::to_value(status)))
                }
                // The bytes on the wire, so what a fixture receives.
                (Some(out), dmx_out::OutputRead::SentFrame { universe, from, count }) => {
                    use dmx_out::DmxOut as _;
                    let last = out.last_sent(*universe);
                    let frame = dmx_out::sent_frame(*universe, *from, *count, last.as_ref()).map_err(Refusal::from)?;
                    Ok(answer(serde_json::to_value(frame)))
                }
                (None, _) => Err(Refusal::Action(actions::ActionError::NotServed {
                    name: action.name().to_string(),
                })),
            },
            // The lights read back (#1151): from the bytes the outlet last
            // published and the patch, so what the rig got.
            Action::LightsRead(read) => {
                lights::check(read).map_err(Refusal::from)?;
                Ok(answer(serde_json::to_value(self.lights_read(*read))))
            }
            // A press on the show's desk (#1149): the contract's rule over what's
            // pressed now, by whoever pressed it; the lights have it from
            // the next frame (the desk is played as one more item).
            // A fixture under test (the fixture tester): held above the show
            // and the desk, as bytes over the outlet's frame, from the next
            // frame the outlet hands out; no build.
            Action::Playback(press) if playback::Tests::tests(press) => {
                let mut tests = self.fixture_tests.lock().unwrap_or_else(PoisonError::into_inner);
                let next = tests.apply(press).map_err(Refusal::Playback)?;
                self.hold_output(&next);
                *tests = next.clone();
                Ok(answer(serde_json::to_value(next)))
            }
            // The stage frozen (STOP, STOP GROOVE): the bytes last sent
            // held over the outlet, intensity at the level asked; nothing
            // of the show or the desk changes under it, so letting go puts
            // back exactly what plays.
            Action::Playback(playback::PlaybackAction::Freeze { level }) => {
                if let Some(level) = level
                    && !(0.0..=1.0).contains(level)
                {
                    return Err(Refusal::Playback(playback::PlaybackError::ParamOutOfRange {
                        param: playback::Param::Level,
                        value: *level,
                    }));
                }
                {
                    let now = level.is_some().then(|| self.freeze_now()).unwrap_or_default();
                    let mut frozen = self.frozen.lock().unwrap_or_else(PoisonError::into_inner);
                    *frozen = match (level, frozen.take()) {
                        (None, _) => None,
                        // Pressed again: the same snapshot at the new
                        // level; one taken before anything was sent
                        // holds nothing, so it's taken again now.
                        (Some(level), Some((bytes, _))) if !bytes.is_empty() => Some((bytes, *level)),
                        (Some(level), _) => Some((now, *level)),
                    };
                }
                let tests = self.fixture_tests.lock().unwrap_or_else(PoisonError::into_inner).clone();
                self.hold_output(&tests);
                Ok(answer(Ok(serde_json::json!({ "frozen": level }))))
            }
            Action::PlaybackRead(playback::PlaybackRead::FixtureTests) => Ok(answer(serde_json::to_value(
                self.fixture_tests.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            ))),
            Action::Playback(press) => {
                use transport::Transport as _;
                let _one = self.pressing.lock().unwrap_or_else(PoisonError::into_inner);
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let reads = self.press_reads(&lighting);
                let by = playback::Owner::Hand {
                    by: format!("person {}", request.by.person.0),
                };
                let was = lighting.live().masters.intensity;
                let at = self.playhead();
                let mut next = self
                    .live_from(&lighting, &reads)
                    .apply(&reads.desk, press, &by, at)
                    .map_err(Refusal::Playback)?;
                // The timeline a select fades in along stands still: in at
                // once, not dark till it plays.
                if !self.transport.sent().playing {
                    let coming = |state: &&mut playback::ColumnState| state.since == Some(at) && !state.live.is_empty();
                    next.columns.values_mut().filter(coming).for_each(|state| state.arrive(at));
                }
                // The grand master scales every intensity as it leaves (the
                // timeline's too), from the next frame; FX size and speed
                // are the desk's clips' (desk-items).
                if (next.masters.intensity - was).abs() > f32::EPSILON {
                    // Over the channels of the rig that's playing
                    // (`Mix::follow`), not of its files as they read now.
                    if self.mix.lock().unwrap_or_else(PoisonError::into_inner).lit_from.is_some() {
                        self.lights.set_level(next.masters.intensity);
                    } else {
                        let channels = intensity_channels(&show_import::pairing::rig(&self.project.state()));
                        self.lights.set_master(next.masters.intensity, channels);
                    }
                }
                lighting.set_live_on(&reads.desk, next.clone());
                // A hold (a black out) pressed over a frozen stage is seen.
                if matches!(press, playback::PlaybackAction::HoldOverShow { on: true }) {
                    self.let_freeze_go();
                }
                // Lit though the transport has stopped.
                self.tell_hands(&lighting);
                Ok(answer(serde_json::to_value(next)))
            }
            // What's pressed on the desk now, the holds that have ended
            // dropped.
            Action::PlaybackRead(playback::PlaybackRead::DeskState) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                Ok(answer(serde_json::to_value(self.live_now(&lighting))))
            }
            // The show made presses of a desk (#1149): one undo step.
            // Each one undo step, the caller's (recorded as theirs, so
            // their undo takes it back).
            Action::DeskConvert(playback::DeskConvert::ConvertShow) => Ok(answer(Ok(self.convert_show(request.by)?))),
            Action::DeskConvert(playback::DeskConvert::DeskFromRig) => Ok(answer(Ok(self.desk_from_rig(request.by, false)?))),
            Action::DeskConvert(playback::DeskConvert::RefreshDesk) => Ok(answer(Ok(self.desk_from_rig(request.by, true)?))),
            // A whole rig into the session (#927): one undo step.
            Action::PatchImport(patch::PatchImport::Pairing) => Ok(answer(Ok(self.pairing_read()))),
            Action::PatchImport(patch::PatchImport::Rig) => {
                let project = self.project.state();
                let rig = show_import::pairing::rig(&project);
                Ok(answer(serde_json::to_value(rig.patch.rig_read(&rig.fixtures))))
            }
            // The open song's show-import steps, run live: each one step.
            Action::ShowImport(show::ShowImportStep::PairVenue) => Ok(answer(Ok(self.pair_venue()))),
            Action::ShowImport(show::ShowImportStep::DrumHitsFromMarkers) => Ok(answer(Ok(self.drum_hits_from_markers()))),
            Action::PatchImport(patch::PatchImport::SetVenueFocusPoint { name, x, y, z }) => Ok(answer(Ok(self
                .venue_focus(name, Some(patch::Vec3 { x: *x, y: *y, z: *z }))
                .map_err(Refusal::PatchImport)?))),
            Action::PatchImport(patch::PatchImport::RemoveVenueFocusPoint { name }) => {
                Ok(answer(Ok(self.venue_focus(name, None).map_err(Refusal::PatchImport)?)))
            }
            Action::PatchImport(patch::PatchImport::SetVenueBeam { name, values }) => {
                Ok(answer(Ok(self.venue_beam(name, Some(values)).map_err(Refusal::PatchImport)?)))
            }
            Action::PatchImport(patch::PatchImport::RemoveVenueBeam { name }) => {
                Ok(answer(Ok(self.venue_beam(name, None).map_err(Refusal::PatchImport)?)))
            }
            Action::PatchImport(patch::PatchImport::ImportVenue { venue, profile }) => Ok(answer(Ok(self
                .import_venue(request.by, venue, profile.as_deref())
                .map_err(Refusal::PatchImport)?))),
            // Where the drums hit: the session's hit items (and markers an
            // older import left), and what its open moved of them.
            Action::LightingItemRead(lighting_item::LightingItemRead::DrumHits) => {
                let project = self.project.state();
                let mut hits = serde_json::to_value(drum_hits::hits_with(&project.marks, project.items.all(), &project.tempo))
                    .expect("our own values serialize");
                hits["opened"] = serde_json::to_value(self.drums_moved.lock().unwrap_or_else(PoisonError::into_inner).clone())
                    .expect("our own values serialize");
                Ok(Some(hits))
            }
            // What a lighting item plays that no press of the desk could.
            Action::LightingItemRead(lighting_item::LightingItemRead::Unreachable { item }) => {
                let project = self.project.state();
                let found = project
                    .items
                    .get(*item)
                    .ok_or(Refusal::LightingItem(lighting_item::LightingItemError::NoSuchItem { id: *item }))?;
                let lights = (found.kind == lighting_item::KIND)
                    .then(|| lighting_item::LightingItem::from_data(&found.data))
                    .flatten()
                    .ok_or(Refusal::LightingItem(lighting_item::LightingItemError::NotLighting { id: *item }))?;
                Ok(answer(serde_json::to_value(desk_items::unreachable(&lights, &project.show.desk))))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// A starting desk from the rig and the show's palettes and effects,
    /// with the palettes it names made, as one undo step, `by`'s: what was
    /// made. `refresh`: given to the desk there is (what it lacks added,
    /// nothing of its own changed); else refused while there is one.
    fn desk_from_rig(&self, by: session::Author, refresh: bool) -> Result<serde_json::Value, actions::Refusal> {
        use project::ProjectAction;
        let project = self.project.state();
        if !refresh && !project.show.desk.columns.is_empty() {
            return Err(actions::Refusal::Playback(playback::PlaybackError::HasADesk));
        }
        let library = light_show::contract::library_from_contract(&project.show.library)
            .map(|(profile, _)| profile.effects)
            .unwrap_or_default();
        let effects: Vec<(String, bool)> = library.iter().map(|(name, recipe)| (name.clone(), recipe.timing.once)).collect();
        // Each group's FX column only what its fixtures can show.
        let needs = |name: &str| {
            let (moves, beam, strobe) = library.get(name).map(show_cook::items::effect_needs).unwrap_or_default();
            desk_items::Needs { moves, beam, strobe }
        };
        let scenes: Vec<String> = project.show.library.scenes.keys().cloned().collect();
        // From the paired venue's rig, and the palettes it offers with the
        // show's own (a focus point stays the venue's, not made again).
        let rig = show_import::pairing::rig(&project);
        let made = desk_items::starting_desk_needing(&rig.patch, &rig.fixtures, &rig.show.palettes, &effects, &needs, &scenes);
        let mut actions: Vec<ProjectAction> = made
            .palettes
            .iter()
            .map(|palette| ProjectAction::Palette(palette::PaletteAction::AddPalette { palette: palette.clone() }))
            .collect();
        // Its hits' scenes (a colour at full) into the library, with it.
        if !made.scenes.is_empty() {
            let mut library = project.show.library.clone();
            for (name, palettes) in &made.scenes {
                library.scenes.insert(
                    name.clone(),
                    show::Json(serde_json::to_string(palettes).expect("palettes serialize")),
                );
            }
            actions.push(ProjectAction::Show(show::ShowAction::SetLibrary { library }));
        }
        let desk = if refresh {
            desk_items::refreshed(&project.show.desk, &made.desk)
        } else {
            made.desk.clone()
        };
        let before: std::collections::BTreeMap<u32, usize> = project.show.desk.columns.iter().map(|c| (c.id.0, c.entries.len())).collect();
        actions.extend(project.show.desk.actions_to(&desk).into_iter().map(ProjectAction::Desk));
        let name = if refresh {
            "desk_convert.refresh_desk"
        } else {
            "desk_convert.desk_from_rig"
        };
        self.project.execute_all(actions).map_err(actions::Refusal::from)?;
        self.record(by, vec![name.to_string()], None);
        Ok(serde_json::json!({
            "columns": desk.columns.iter().map(|c| serde_json::json!({ "column": c.id.0, "name": c.name, "entries": c.entries.len(), "added": c.entries.len() - before.get(&c.id.0).copied().unwrap_or(0) })).collect::<Vec<_>>(),
            "palettes_made": made.palettes.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "scenes_made": made.scenes.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(),
        }))
    }

    /// Every lighting item made presses of a desk made for them, the FX
    /// palettes its entries name added, as one undo step: what was made,
    /// and how many clips stay as they were (no press plays them).
    fn convert_show(&self, by: session::Author) -> Result<serde_json::Value, actions::Refusal> {
        use project::ProjectAction;
        let project = self.project.state();
        if !project.show.desk.columns.is_empty() {
            return Err(actions::Refusal::Playback(playback::PlaybackError::HasADesk));
        }
        let lighting: Vec<&item::Item> = project.items.all().iter().filter(|item| item.kind == lighting_item::KIND).collect();
        let read: Vec<lighting_item::LightingItem> = lighting
            .iter()
            .filter_map(|item| lighting_item::LightingItem::from_data(&item.data))
            .collect();
        if read.len() != lighting.len() {
            return Err(actions::Refusal::LightingItem(lighting_item::LightingItemError::NotLighting {
                id: lighting
                    .iter()
                    .find(|i| lighting_item::LightingItem::from_data(&i.data).is_none())
                    .map_or(item::ItemId(0), |i| i.id),
            }));
        }
        let converted = desk_items::convert(&read, &project.show.palettes);
        let mut actions: Vec<ProjectAction> = converted
            .palettes
            .iter()
            .map(|palette| ProjectAction::Palette(palette::PaletteAction::AddPalette { palette: palette.clone() }))
            .collect();
        actions.extend(project.show.desk.actions_to(&converted.desk).into_iter().map(ProjectAction::Desk));
        let mut presses = 0;
        let mut left = 0;
        for (item, lit) in lighting.iter().zip(&converted.items) {
            presses += lit
                .clips
                .values()
                .filter(|c| matches!(c.content, lighting_item::ClipContent::Press { .. }))
                .count();
            left += desk_items::unreachable(lit, &converted.desk).len();
            actions.push(ProjectAction::Item(item::ItemAction::SetItemData {
                id: item.id,
                data: lit.to_data(),
            }));
        }
        self.project.execute_all(actions).map_err(actions::Refusal::from)?;
        self.record(by, vec!["desk_convert.convert_show".to_string()], None);
        Ok(serde_json::json!({
            "columns": converted.desk.columns.len(),
            "entries": converted.desk.columns.iter().map(|c| c.entries.len()).sum::<usize>(),
            "fx_palettes": converted.palettes.len(),
            "presses": presses,
            "left_as_they_were": left,
        }))
    }

    /// `venue` (a venue folder's path, or a venue of the lighting data by
    /// name where a checkout has it) as the session's rig, its roles bound
    /// for `profile` (a path; Studio's own `ignition.ig-profile` by
    /// default), its fixture types from those Studio carries, as one undo step; what came in,
    /// and what didn't (fixtures whose type Studio doesn't know).
    fn import_venue(&self, by: session::Author, venue: &str, profile: Option<&str>) -> Result<serde_json::Value, patch::PatchImportError> {
        use patch::PatchImportError as E;
        use show_import::pairing::{self, PairError};
        // Pairs the session with the venue (`show.venue`, a venue's name
        // among Studio's or its folder's path): nothing of the rig copied in
        // (features/lighting/WIRING.md, "A session and its venue"). A copy
        // an older import made is dropped, its differences reported.
        let refused = |why: PairError| match why {
            PairError::NoVenue { venue, known } => E::NoVenue { venue, known },
            PairError::Unreadable { why, .. } | PairError::Safety { why, .. } => E::Unreadable { why },
        };
        let state = self.project.state();
        let mut actions: Vec<project::ProjectAction> = Vec::new();
        if let Some(path) = profile
            && state.show.profile != path
        {
            actions.push(show::ShowAction::SetProfile { profile: path.to_string() }.into());
        }
        let read = pairing::read(venue, profile.unwrap_or(&state.show.profile)).map_err(refused)?;
        if read.patch.fixtures().next().is_none() {
            return Err(E::NothingPatched);
        }
        let migration = pairing::migration(&state, venue).map_err(refused)?;
        actions.extend(migration.actions.iter().cloned());
        // The profile's colours and splits, and its library when the show
        // has none: the session's own from now on, as before.
        let mut palettes = Vec::new();
        for colour in &read.colours {
            if state.show.palettes.get(colour.kind(), &colour.name).is_none() {
                palettes.push(colour.name.clone());
                actions.push(project::ProjectAction::Palette(palette::PaletteAction::AddPalette {
                    palette: colour.clone(),
                }));
            }
        }
        let library = state.show.library.is_empty() && !read.library.is_empty();
        if library {
            actions.push(
                show::ShowAction::SetLibrary {
                    library: read.library.clone(),
                }
                .into(),
            );
        }
        self.project
            .execute_all(actions)
            .map_err(|why| E::Unreadable { why: why.to_string() })?;
        self.record(by, vec!["patch_import.import_venue".to_string()], None);
        let patch = &read.patch;
        Ok(serde_json::json!({
            "venue": venue,
            "paired": true,
            "fixtures": patch.fixtures().count(),
            "types": read.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>(),
            "groups": patch.groups().iter().map(|g| serde_json::json!({ "name": g.name, "count": g.chans.len() })).collect::<Vec<_>>(),
            "focus_points": patch.focus_points().iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "roles": patch.bindings().roles.keys().collect::<Vec<_>>(),
            "palettes": palettes,
            "library": if library { "the profile's effects, looks and tricks" } else { "the show's own, kept" },
            "notes": read.notes,
            "copy_dropped": migration.dropped,
            "differences": migration.differences,
            "kept": migration.kept,
            "left_out": read.unknown.iter().map(|(chan, maker, model)| serde_json::json!({ "chan": chan, "maker": maker, "model": model })).collect::<Vec<_>>(),
        }))
    }

    /// A session just opened, paired with its venue: one that copied a
    /// venue in (its link, else the copy's own venue name) has the copy
    /// dropped, as one step, each difference kept for
    /// [`pairing_read`](Self::pairing_read); one paired already, nothing.
    /// Every step a song takes when its session opens, however it opened
    /// (`Engine::open`, `project_file.open_session`, a setlist's switch, an
    /// outside player followed): its media folder (the store, video, peaks),
    /// its venue paired, its drums' markers made hit items, its mix heard and
    /// its loudness measured from nothing. Run by the
    /// engine on each new open ([`song_opened_if_new`](Self::song_opened_if_new)).
    pub fn song_opened(&self) {
        if let Some(folder) = self.session.folder() {
            self.media_in(&folder);
        }
        // A cue by hand is a cue of the show before's: its numbers are
        // another cue's in this one.
        let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
        lighting.take_hand(None);
        self.keep_panic();
        self.pair_opened();
        // A freeze is the song before's stage, on its rig: held till this one
        // lands ([`keep_holds`](Self::keep_holds)).
        if lighting.landing() == 0 {
            self.let_freeze_go();
        } else {
            self.freeze_lands.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.hold_tested();
        self.drums_opened();
        // Left on when the song was last shut: a comparison is over by now.
        let over = self.project.state().no_longer_compared();
        if !over.is_empty()
            && let Err(why) = self.project.execute_all(over.into_iter().map(Into::into).collect())
        {
            tracing::warn!(%why, "a kit still plays as it was recorded");
        }
        self.heard_afresh();
    }

    /// The song open isn't the one playing yet: till it lands, the playhead
    /// and the lights are the last song's.
    #[must_use]
    pub fn song_coming(&self) -> bool {
        self.lighting.landing() != 0
    }

    /// A panic is the room's, not a song's: on when another song was opened,
    /// it's on in that one too, and one cleared since isn't back with it.
    fn keep_panic(&self) {
        let on = self.lights.panicked();
        if self.project.state().safety.panic == on {
            return;
        }
        let action = if on {
            light_safety::SafetyAction::Panic
        } else {
            light_safety::SafetyAction::ClearPanic
        };
        if let Err(why) = self.project.execute(action.into()) {
            tracing::error!(error = %why, "the panic wasn't carried into the song opened");
        }
    }

    /// [`song_opened`](Self::song_opened), when the session opened a song
    /// since it last ran: called after every action the engine runs
    /// ([`run`](Self::run)), every setlist perform
    /// ([`perform`](Self::perform), the window's, a followed player's), each
    /// offline render (a hand-over) and [`open`](Self::open), so a switch
    /// however made is caught.
    pub fn song_opened_if_new(&self) {
        let opens = self.session.opens();
        {
            let mut seen = self.songs_seen.lock().unwrap_or_else(PoisonError::into_inner);
            if *seen == opens {
                return;
            }
            *seen = opens;
        }
        self.forget_rides();
        // Still recording the song before: its takes put in that one.
        self.recording_over();
        self.song_opened();
        self.recover_recordings();
    }

    /// `show_import.pair_venue`: [`pair_opened`](Self::pair_opened) on the
    /// open song, live; what it did.
    fn pair_venue(&self) -> serde_json::Value {
        self.pair_opened();
        match self.paired.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            Some(Ok(migration)) => {
                serde_json::json!({ "venue": migration.venue, "dropped": migration.dropped, "differences": migration.differences, "kept": migration.kept })
            }
            Some(Err(why)) => serde_json::json!({ "error": why.to_string() }),
            None => serde_json::json!({ "venue": null, "says": "the session holds no copy of a venue: nothing to pair" }),
        }
    }

    /// `show_import.drum_hits_from_markers`: [`drums_opened`](Self::drums_opened)
    /// on the open song, live; what moved.
    fn drum_hits_from_markers(&self) -> serde_json::Value {
        self.drums_opened();
        match self.drums_moved.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            Some(migration) => {
                let mut said = serde_json::to_value(&migration).expect("our own values serialize");
                said["total"] = serde_json::json!(migration.total());
                said
            }
            None => serde_json::json!({ "total": 0, "says": "no drum markers: nothing to move" }),
        }
    }

    pub(crate) fn pair_opened(&self) {
        use show_import::pairing;
        let span = tracing::info_span!(
            "engine.pair_opened",
            lighting.venue = tracing::field::Empty,
            lighting.pairing.steps = tracing::field::Empty,
            lighting.pairing.differences = tracing::field::Empty,
            error.reason = tracing::field::Empty
        );
        let _entered = span.enter();
        let state = self.project.state();
        let Some(venue) = pairing::venue_of(&state) else {
            *self.paired.lock().unwrap_or_else(PoisonError::into_inner) = None;
            return;
        };
        span.record("lighting.venue", venue.as_str());
        let migrated = pairing::migration(&state, &venue);
        match &migrated {
            Ok(migration) if !migration.actions.is_empty() => {
                span.record("lighting.pairing.steps", migration.actions.len())
                    .record("lighting.pairing.differences", migration.differences.len());
                if let Err(why) = self.project.execute_all(migration.actions.clone()) {
                    span.record("error.reason", why.to_string());
                } else {
                    self.record(
                        session::Author::LOCAL,
                        vec!["patch_import.import_venue".to_string()],
                        Some(format!("Pair with {venue}")),
                    );
                }
            }
            Ok(_) => {}
            Err(why) => {
                span.record("error.reason", why.to_string());
            }
        }
        *self.paired.lock().unwrap_or_else(PoisonError::into_inner) = Some(migrated);
    }

    /// A session just opened whose drums' onsets are markers (an older
    /// import's): each moved to a hit item on its drum's track in the
    /// Ignition folder, as one step, the band's markers kept; what moved
    /// kept for `lighting_item_read.drum_hits`'s `opened`. One with none,
    /// nothing.
    pub(crate) fn drums_opened(&self) {
        let span = tracing::info_span!(
            "engine.drums_opened",
            lighting.drum_hits.moved = tracing::field::Empty,
            error.reason = tracing::field::Empty
        );
        let _entered = span.enter();
        let migration = show_import::drum_markers::migration(&self.project.state());
        if migration.actions.is_empty() {
            *self.drums_moved.lock().unwrap_or_else(PoisonError::into_inner) = None;
            return;
        }
        span.record("lighting.drum_hits.moved", migration.total());
        match self.project.execute_all(migration.actions.clone()) {
            Ok(()) => {
                self.record(
                    session::Author::LOCAL,
                    vec!["marker.remove_marker".to_string(), "item.add_item".to_string()],
                    Some(format!("Drum hits off the markers ({})", migration.total())),
                );
                *self.drums_moved.lock().unwrap_or_else(PoisonError::into_inner) = Some(migration);
            }
            Err(why) => {
                span.record("error.reason", why.to_string());
            }
        }
    }

    /// A focus point of the paired venue set at `at` (or taken out, `None`):
    /// the venue's `palettes.json` written, the stage made again from it.
    /// Not a step of the session's history (the session didn't change):
    /// undo doesn't reach it.
    fn venue_focus(&self, name: &str, at: Option<patch::Vec3>) -> Result<serde_json::Value, patch::PatchImportError> {
        use patch::PatchImportError as E;
        use show_import::pairing::{self, PairError};
        let refused = |why: PairError| match why {
            PairError::NoVenue { venue, known } => E::NoVenue { venue, known },
            PairError::Unreadable { why, .. } | PairError::Safety { why, .. } => E::Unreadable { why },
        };
        let state = self.project.state();
        let venue = pairing::link(&state).ok_or(E::NotPaired)?.to_string();
        match at {
            Some(at) => pairing::set_focus_point(&venue, name, at).map_err(refused)?,
            None if pairing::remove_focus_point(&venue, name).map_err(refused)? => {}
            None => return Err(E::NoFocusPoint { name: name.to_string() }),
        }
        // The venue read again (its files' stamps changed): the stage too.
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).follow(&state);
        Ok(
            serde_json::json!({ "venue": venue, "name": name, "at": at, "dir": pairing::find(&venue).ok().map(|d| d.display().to_string()) }),
        )
    }

    /// A beam preset of the paired venue set to `values` (or taken out,
    /// `None`): the venue's `beams.json` written, the stage made again from
    /// it. Not a step of the session's history.
    fn venue_beam(&self, name: &str, values: Option<&[(fixture::Attribute, f32)]>) -> Result<serde_json::Value, patch::PatchImportError> {
        use patch::PatchImportError as E;
        use show_import::pairing::{self, PairError};
        let refused = |why: PairError| match why {
            PairError::NoVenue { venue, known } => E::NoVenue { venue, known },
            PairError::Unreadable { why, .. } | PairError::Safety { why, .. } => E::Unreadable { why },
        };
        let state = self.project.state();
        let venue = pairing::link(&state).ok_or(E::NotPaired)?.to_string();
        match values {
            Some(values) => pairing::set_beam(&venue, name, values).map_err(refused)?,
            None if pairing::remove_beam(&venue, name).map_err(refused)? => {}
            None => return Err(E::NoBeam { name: name.to_string() }),
        }
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).follow(&state);
        Ok(serde_json::json!({ "venue": venue, "name": name, "values": values }))
    }

    /// The session's pairing, read (`patch_import.pairing`).
    fn pairing_read(&self) -> serde_json::Value {
        use show_import::pairing;
        let state = self.project.state();
        let rig = pairing::rig(&state);
        let opened = self.paired.lock().unwrap_or_else(PoisonError::into_inner).clone();
        serde_json::json!({
            "venue": pairing::link(&state),
            "reads": rig.venue.is_some(),
            "error": rig.error.as_ref().map(ToString::to_string),
            "dir": rig.venue.as_ref().map(|v| v.dir.display().to_string()),
            "holds_a_copy": pairing::holds_a_venue(&state),
            "opened": match opened {
                Some(Ok(migration)) => serde_json::json!({ "venue": migration.venue, "dropped": migration.dropped, "differences": migration.differences, "kept": migration.kept }),
                Some(Err(why)) => serde_json::json!({ "error": why.to_string() }),
                None => serde_json::Value::Null,
            },
            "unmapped": rig.unmapped,
        })
    }

    /// The desk live at the playhead: a hold whose column's next clip has
    /// come (or whose bars have run out) dropped, and the desk kept so
    /// (#1149 step 5), so what's read and what's pressed next agree with
    /// what plays.
    fn live_now(&self, lighting: &lighting_item_player::LightingSource) -> playback::Live {
        self.live_from(lighting, &self.press_reads(lighting))
    }

    /// [`live_now`](Self::live_now) from `reads`.
    fn live_from(&self, lighting: &lighting_item_player::LightingSource, reads: &PressRead) -> playback::Live {
        let live = lighting.live();
        if reads.starts.is_empty()
            && live
                .columns
                .values()
                .all(|s| s.live.is_empty() && s.flashed.is_none() && s.released.is_empty())
        {
            return live;
        }
        let now = desk_items::expire_from(&live, &reads.starts, &reads.tempo, self.playhead());
        if now != live {
            lighting.keep_live(&live, now.clone());
        }
        now
    }

    /// What's held on the desk kept to the playhead, from the control loop
    /// ([`link_tick`](Self::link_tick)): a jump back, a loop or another song
    /// doesn't drop what a hand holds, nor fire again a hit let go
    /// (`desk_items::expire_from`). At `now_us`, the loop's clock: what's
    /// over is looked for a few times a second.
    pub(crate) fn keep_holds(&self, now_us: u64) {
        use transport::Transport as _;
        let Ok(mut mix) = self.mix.try_lock() else { return };
        let lighting = mix.lighting.clone();
        let now = self.transport.now();
        lighting.landed(now);
        // Under the mix's lock: no song comes in between the two.
        let mut landed = lighting.landing() == 0;
        // A venue edited: what goes out is the old one's till a frame made on
        // the new is, a few blocks after its build is taken. A second at most:
        // a show nothing plays has none.
        if landed && mix.repatching {
            let (seen, waited) = mix.repatched_at.unwrap_or((now, now));
            let waited = if lighting.waiting() { now } else { waited };
            mix.repatched_at = Some((seen, waited));
            landed = now > waited + u64::from(self.config.rate.hz()) / 20 || now > seen + u64::from(self.config.rate.hz());
        }
        if landed {
            (mix.repatching, mix.repatched_at) = (false, None);
            mix.lights.landed();
        }
        let repatched = landed && std::mem::take(&mut mix.repatched);
        drop(mix);
        if landed && self.freeze_lands.swap(false, std::sync::atomic::Ordering::Relaxed) || repatched {
            self.let_freeze_go();
        }
        // What's under test is where it's patched now.
        if repatched {
            self.hold_tested();
        }
        let (live, now) = (lighting.live(), self.playhead());
        let ahead = |at: Option<f64>| at.is_some_and(|at| at > now);
        let looks = now_us % 50_000 < 5_000;
        if live
            .columns
            .values()
            .any(|state| ahead(state.since) || ahead(state.flashed) || (looks && (state.since.is_some() || !state.released.is_empty())))
        {
            self.live_from(&lighting, &self.press_reads(&lighting));
        }
    }

    /// What a press reads of the project: the batch's, while one is held
    /// and nothing else ran since; else taken from `lighting`'s cached
    /// context (no full project clone or JSON parse) when available, falling
    /// back to reading the project directly before any track has followed.
    fn press_reads(&self, lighting: &lighting_item_player::LightingSource) -> std::sync::Arc<PressRead> {
        let mut held = self.press_reads.lock().unwrap_or_else(PoisonError::into_inner);
        if held.depth > 0
            && let Some(reads) = &held.reads
        {
            return reads.clone();
        }
        let reads = if let Some((desk, starts, tempo)) = lighting.playback_context() {
            std::sync::Arc::new(PressRead { desk, starts, tempo })
        } else {
            let project = self.project.state();
            std::sync::Arc::new(PressRead {
                starts: std::sync::Arc::new(desk_items::press_starts(project.items.all(), &project.tempo)),
                desk: project.show.desk,
                tempo: project.tempo,
            })
        };
        if held.depth > 0 {
            held.reads = Some(reads.clone());
        }
        reads
    }

    /// The project may have changed: the next press reads it again.
    pub(crate) fn press_reads_stale(&self) {
        self.press_reads.lock().unwrap_or_else(PoisonError::into_inner).reads = None;
    }

    /// `read` answered from the lights the outlet last published: none
    /// when the project has no lighting (no universe published).
    fn lights_read(&self, read: lights::LightsRead) -> Option<serde_json::Value> {
        let sent = self.lights()?;
        let project = self.project.state();
        let answer = |value: Result<serde_json::Value, serde_json::Error>| value.expect("our own values serialize");
        match read {
            lights::LightsRead::Safety => {
                let held = |t: show_cook::tick::SafetyTotals| lights::Held {
                    flashes: t.strobe_limited,
                    levels: t.clamped,
                    heads_stopped: t.stopped,
                    heads_dark: t.darkened,
                    heads_lit: t.lit,
                };
                let (now, ever) = self.lighting.safety();
                let rules = &project.safety;
                Some(answer(serde_json::to_value(lights::LightsSafety {
                    panic: rules.panic,
                    strobes_off: !rules.strobe.enabled,
                    slowed: ever.slowed,
                    slowed_to_hz: ever.slowed_to,
                    now: held(now),
                    ever: held(ever),
                })))
            }
            lights::LightsRead::Frame { universe, bytes } => {
                let rig = show_import::pairing::rig(&project);
                let readings = stage_picture::readings(&rig.patch, &rig.fixtures, |n| sent.universe(n));
                let groups = rig.patch.groups();
                let fixtures = readings
                    .into_iter()
                    .filter(|reading| universe.is_none_or(|u| reading.address.is_some_and(|(at, _)| at == u)))
                    .map(|reading| lights::FixtureLight {
                        chan: reading.fixture.chan,
                        groups: groups
                            .iter()
                            .filter(|group| group.chans.contains(&reading.fixture.chan))
                            .map(|group| group.name.clone())
                            .collect(),
                        address: reading.address,
                        place: reading.placed.then_some((reading.fixture.x, reading.fixture.y)),
                        level: reading.fixture.intensity,
                        colour: reading.fixture.colour.map(|c| f32::from(c) / 255.0),
                        pan: reading.fixture.pan,
                        tilt: reading.fixture.tilt,
                        strobe: reading.strobe,
                        name: reading.fixture.name,
                    })
                    .collect();
                let universes = if bytes {
                    sent.numbers
                        .iter()
                        .zip(&sent.levels)
                        .filter(|(n, _)| **n != 0 && universe.is_none_or(|u| u == **n))
                        .map(|(n, levels)| lights::UniverseBytes {
                            universe: *n,
                            bytes: levels.to_vec(),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                Some(answer(serde_json::to_value(lights::LightsFrame { fixtures, universes })))
            }
            lights::LightsRead::Picture { width, height } => {
                use base64::Engine as _;
                let rig = show_import::pairing::rig(&project);
                let picture = stage_picture::picture(&rig.patch, &rig.fixtures, |n| sent.universe(n));
                let png = stage_picture::png(&picture, (width, height));
                Some(answer(serde_json::to_value(lights::StagePng {
                    width,
                    height,
                    png_base64: base64::engine::general_purpose::STANDARD.encode(png),
                })))
            }
        }
    }

    /// The lighting items' builds held until the returned guard drops, then
    /// built once if anything changed: for a batch of desk presses (a busk
    /// hold is a press a column), each of which would build the whole show.
    #[must_use]
    pub fn hold_lighting_builds(&self) -> LightingHold {
        let built = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.hold();
        let mut held = self.press_reads.lock().unwrap_or_else(PoisonError::into_inner);
        held.depth += 1;
        LightingHold {
            _built: built,
            reads: self.press_reads.clone(),
        }
    }

    /// How many times the lighting items' show was built, ever (an edit to
    /// one builds it; an edit to nothing lit doesn't).
    pub fn lighting_builds(&self) -> u64 {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.builds()
    }

    /// The cue taken by hand over the lighting items, if one is.
    pub fn hand(&self) -> Option<(show::CueListId, show::CueId)> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.hand()
    }

    /// The lights as they leave the engine: every universe the lighting
    /// outlet last published (what DMX out sends), as the stage reads them.
    /// None when the project has no lighting.
    pub fn lights(&self) -> Option<dmx_outlet::Lights> {
        self.lights.lights()
    }

    /// Where the lighting goes from now on: an output service (the network,
    /// or an in-memory one in a test), or nowhere.
    pub fn set_dmx_out(&self, out: Option<DmxOutRef>) {
        self.dmx.set(out);
    }

    /// The DMX output the lighting goes to: its outputs listed, a universe
    /// patched to one (`dmx_out::OutputAction`).
    pub fn dmx_out(&self) -> Option<DmxOutRef> {
        self.dmx.get()
    }

    /// Whether the room is blind to the lights (`dmx_output.set_blind`).
    pub fn dmx_blind(&self) -> bool {
        self.dmx.blinded().is_some()
    }

    /// Offer the lighting outlet's universes to the DMX output now, stamped
    /// `at` seconds (what the forwarding thread does a few dozen times a
    /// second). Whether there was anything to offer.
    pub fn send_lights(&self, at: f64) -> bool {
        let offered = self.lights.lights().is_some() && self.dmx.get().is_some();
        dmx_outlet::forward_once(&self.lights, &self.dmx, at);
        offered
    }
}

/// (channel, universe, level) of what a test holds.
type Bytes = Vec<(u16, u16, u8)>;

/// Every fixture under test as bytes: (universe, channel from 0, byte) at
/// each of its addresses, every channel of its footprint, through its mode
/// on `rig` (the paired venue's, else the session's); and its strobe
/// channels stopped, which the outlet lays over them while the safety rules
/// have strobes off. A fixture not in the rig, or of an unknown mode, holds
/// nothing.
fn held_bytes(rig: &show_import::pairing::Rig<'_>, tests: &playback::Tests) -> (Bytes, Bytes) {
    let (mut held, mut strobes) = (Vec::new(), Vec::new());
    for (chan, test) in &tests.fixtures {
        let Some(patched) = rig.patch.get(*chan) else { continue };
        let Ok(mode) = rig.fixtures.check_fixture(&patched.fixture) else {
            continue;
        };
        let bytes = fixture_test::bytes(&mode.channels, &mode.rest, test);
        let byte = |offset| bytes.iter().find(|(at, _)| *at == offset).map(|(_, byte)| *byte);
        let still = fixture_test::strobes_stopped(&mode.channels, &mode.rest, byte);
        for address in &patched.addresses {
            let at = |offset: u16| address.start_channel.saturating_sub(1).saturating_add(offset);
            held.extend(bytes.iter().map(|(offset, byte)| (address.universe, at(*offset), *byte)));
            strobes.extend(still.iter().map(|(offset, byte)| (address.universe, at(*offset), *byte)));
        }
    }
    (held, strobes)
}

/// One byte of a frozen stage: where it goes, what it was, whether it's
/// an intensity (a dimmer, or a colour emitter of a fixture with none) the
/// freeze's level scales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frozen {
    universe: u16,
    channel: u16,
    byte: u8,
    scales: bool,
}

/// `bytes` at `level`: each intensity scaled.
fn frozen_at(bytes: &[Frozen], level: f32) -> Vec<(u16, u16, u8)> {
    bytes
        .iter()
        .map(|b| {
            (
                b.universe,
                b.channel,
                if b.scales {
                    (f32::from(b.byte) * level).round().clamp(0.0, 255.0) as u8
                } else {
                    b.byte
                },
            )
        })
        .collect()
}

/// The universes `rig`'s fixtures are patched on.
pub(crate) fn universes(rig: &show_import::pairing::Rig<'_>) -> Vec<u16> {
    let mut numbers: Vec<u16> = rig
        .patch
        .fixtures()
        .flat_map(|patched| patched.addresses.iter().map(|a| a.universe))
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

/// Every intensity channel of the rig (universe, channel from 0): a
/// dimmer, or a colour emitter of a fixture with none.
pub(crate) fn intensity_channels(rig: &show_import::pairing::Rig<'_>) -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    for patched in rig.patch.fixtures() {
        let Ok(mode) = rig.fixtures.check_fixture(&patched.fixture) else {
            continue;
        };
        let map = &mode.channels;
        let dimmed = map.channels.iter().any(|(_, attr)| *attr == fixture::Attribute::Dimmer);
        for (offset, attr) in &map.channels {
            let scales = match attr {
                fixture::Attribute::Dimmer => true,
                fixture::Attribute::ColorAdd { .. } => !dimmed,
                _ => false,
            };
            if scales {
                out.extend(
                    patched
                        .addresses
                        .iter()
                        .map(|a| (a.universe, a.start_channel.saturating_sub(1).saturating_add(*offset))),
                );
            }
        }
    }
    // A fixture patched lamp by lamp is as many records on one footprint:
    // scaled once, not once a lamp.
    out.sort_unstable();
    out.dedup();
    out
}

/// The rig's channels that step (universe, channel from 0): a shutter's or a
/// wheel's byte between two of theirs is another one altogether.
pub(crate) fn step_channels(stage: &show_cook::Stage) -> Vec<(u16, u16)> {
    use fixture::Attribute as A;
    let steps = |attr: &A| matches!(attr, A::Strobe | A::ColorWheel { .. } | A::GoboWheel { .. });
    let mut out = Vec::new();
    for (_, patched) in stage.table.iter() {
        for (offset, _) in patched.map.channels.iter().filter(|(_, attr)| steps(attr)) {
            out.extend(
                patched
                    .addresses()
                    .map(|a| (a.universe, a.start_channel.saturating_sub(1).saturating_add(*offset))),
            );
        }
    }
    out
}

/// The channels of the rig (universe, channel from 0) an on-stop may leave as
/// they are: where a head points, and, on a fixture whose dimmer takes its
/// light away, its shutter, wheels, zoom, focus and iris. Nothing else (a
/// lamp's or a hazer's channel, one nobody named), and no channel that's light
/// to any fixture on it.
///
/// Every one of them where the rules ask (`on_stop_keeps_heads`). With
/// movement limits set, where a head points alone: scaled to the end of its
/// travel, a head would swing past them, lit on the way down. None otherwise.
pub(crate) fn steady_channels(rig: &show_import::pairing::Rig<'_>) -> Vec<(u16, u16)> {
    use fixture::Attribute as A;
    let keeps = rig.safety.on_stop_keeps_heads;
    if !keeps && rig.safety.movement.is_empty() {
        return Vec::new();
    }
    let (mut steady, mut light) = (Vec::new(), std::collections::BTreeSet::new());
    for patched in rig.patch.fixtures() {
        let Ok(mode) = rig.fixtures.check_fixture(&patched.fixture) else {
            continue;
        };
        let map = &mode.channels;
        let keeps = keeps && map.offset_of(&A::Dimmer).is_some();
        for (offset, attr) in &map.channels {
            let at = patched
                .addresses
                .iter()
                .map(|a| (a.universe, a.start_channel.saturating_sub(1).saturating_add(*offset)));
            match attr {
                A::Dimmer | A::ColorAdd { .. } => light.extend(at),
                A::Pan | A::PanFine | A::Tilt | A::TiltFine => steady.extend(at),
                A::Strobe | A::ColorWheel { .. } | A::GoboWheel { .. } | A::Zoom | A::Focus | A::Iris if keeps => steady.extend(at),
                _ => {}
            }
        }
    }
    steady.retain(|at| !light.contains(at));
    steady
}

/// The rig's moving heads as the wire has them, for the outlet to keep
/// (`dmx_outlet::heads`): each at each of its addresses.
pub(crate) fn wire_heads(
    stage: &show_cook::Stage,
    kept_out: &std::collections::BTreeMap<fixture::ChanId, f32>,
) -> Vec<dmx_outlet::heads::Head> {
    use dmx_outlet::heads::{Axis, Head};
    use fixture::Attribute as A;
    let mut heads = Vec::new();
    for (chan, patched) in stage.table.iter() {
        let map = &patched.map;
        for address in patched.addresses() {
            let at = |offset: u16| address.start_channel.saturating_sub(1).saturating_add(offset);
            let axis = |coarse, fine, turns_deg: f32| {
                map.offset_of(&coarse).map(|coarse| Axis {
                    coarse: at(coarse),
                    fine: map.offset_of(&fine).map(at),
                    turns_deg,
                })
            };
            // As `dmx-encode` has them turn.
            let axes = [axis(A::Pan, A::PanFine, 540.0), axis(A::Tilt, A::TiltFine, 270.0)];
            if axes == [None, None] {
                continue;
            }
            // Its light: its dimmer, else its emitters, else its shutter.
            let light = |is: &dyn Fn(&A) -> bool| -> Vec<u16> { map.channels.iter().filter(|(_, a)| is(a)).map(|(o, _)| at(*o)).collect() };
            let light = [
                light(&|a| *a == A::Dimmer),
                light(&|a| matches!(a, A::ColorAdd { .. })),
                light(&|a| *a == A::Strobe),
            ]
            .into_iter()
            .find(|channels| !channels.is_empty())
            .unwrap_or_default();
            heads.push(Head {
                universe: address.universe,
                axes,
                light,
                kept_out: kept_out.get(&chan).copied(),
            });
        }
    }
    heads
}

/// What hands have pressed on the desk, as one number (0: nothing): what a
/// stopped transport's lights give way to (`dmx_outlet::Hands`).
/// By name: the next song's desk has other numbers, and nobody pressed.
fn pressed(live: &playback::Live, desk: &playback::Desk, cue: Option<(show::CueListId, show::CueId)>) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut columns: Vec<u64> = Vec::new();
    cue.map(|(list, cue)| (list.0, cue.0)).hash(&mut hasher);
    for (column, state) in &live.columns {
        let selected: &[playback::EntryId] = match &state.owner {
            playback::Owner::Hand { .. } => &state.live,
            _ => &[],
        };
        if selected.is_empty() && state.held.is_empty() && state.effects.is_empty() {
            continue;
        }
        let params = serde_json::to_string(&state.params).unwrap_or_default();
        let named = desk.column(*column);
        let entries = |ids: &[playback::EntryId]| -> Vec<(Option<String>, Option<playback::EntryId>)> {
            let name = |id: &playback::EntryId| named.and_then(|column| column.entry(*id)).map(|entry| entry.name.clone());
            // One the desk hasn't got yet, by its number.
            ids.iter().map(|id| (name(id), Some(*id).filter(|_| name(id).is_none()))).collect()
        };
        let which = (named.map(|column| &column.name), Some(column).filter(|_| named.is_none()));
        let mut one = std::collections::hash_map::DefaultHasher::new();
        (which, entries(selected), entries(&state.held), &state.effects, params).hash(&mut one);
        columns.push(one.finish());
    }
    // In no order: the other desk has them in another.
    columns.sort_unstable();
    columns.hash(&mut hasher);
    if cue.is_some() || !columns.is_empty() {
        hasher.finish().max(1)
    } else {
        0
    }
}

/// Every patched fixture's footprint in `sent` as bytes to hold: strobes
/// stopped (a frozen stage doesn't flash), each intensity marked.
fn freeze_bytes(rig: &show_import::pairing::Rig<'_>, sent: &dmx_outlet::Lights) -> Vec<Frozen> {
    let mut out = Vec::new();
    for patched in rig.patch.fixtures() {
        let Ok(mode) = rig.fixtures.check_fixture(&patched.fixture) else {
            continue;
        };
        let map = &mode.channels;
        let dimmed = map.channels.iter().any(|(_, attr)| *attr == fixture::Attribute::Dimmer);
        let footprint = map.footprint.max(map.channels.iter().map(|(o, _)| o + 1).max().unwrap_or(0));
        for address in &patched.addresses {
            let Some(universe) = sent.universe(address.universe) else {
                continue;
            };
            let first = address.start_channel.saturating_sub(1);
            let still = fixture_test::strobes_stopped(map, &mode.rest, |offset| {
                universe.get(usize::from(first.saturating_add(offset))).copied()
            });
            for offset in 0..footprint {
                let channel = address.start_channel.saturating_sub(1).saturating_add(offset);
                let Some(byte) = universe.get(usize::from(channel)) else { continue };
                let attr = map.channels.iter().find(|(o, _)| *o == offset).map(|(_, attr)| attr);
                let scales = match attr {
                    Some(fixture::Attribute::Dimmer) => true,
                    Some(fixture::Attribute::ColorAdd { .. }) => !dimmed,
                    _ => false,
                };
                let byte = still.iter().find(|(o, _)| *o == offset).map_or(*byte, |(_, b)| *b);
                out.push(Frozen {
                    universe: address.universe,
                    channel,
                    byte,
                    scales,
                });
            }
        }
    }
    out
}

impl Engine {
    /// The stage as it plays, frozen: under the grand master, which goes on
    /// over it.
    fn freeze_now(&self) -> Vec<Frozen> {
        let Some(sent) = self.lights.published() else {
            return Vec::new();
        };
        // On the rig those bytes were made for (`Mix::follow`): its files may
        // say another by now.
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((patch, fixtures, show)) = &mix.lit_from {
            use std::borrow::Cow;
            let rig = show_import::pairing::Rig {
                patch: Cow::Borrowed(patch),
                fixtures: Cow::Borrowed(fixtures),
                show: Cow::Borrowed(show),
                safety: Cow::Owned(light_safety::SafetyRules::default()),
                venue: None,
                error: None,
                unmapped: Vec::new(),
            };
            return freeze_bytes(&rig, &sent);
        }
        drop(mix);
        freeze_bytes(&show_import::pairing::rig(&self.project.state()), &sent)
    }

    /// The outlet told what hands have on the lights: as it is once told, two
    /// presses at once or not.
    fn tell_hands(&self, lighting: &lighting_item_player::LightingSource) {
        let _one = self.telling.lock().unwrap_or_else(PoisonError::into_inner);
        let live = lighting.live();
        let desk = lighting.playback_context().map(|(desk, ..)| desk).unwrap_or_default();
        self.lights.set_hands(live.over_show, pressed(&live, &desk, lighting.hand()));
    }

    /// The engine is ending: under an on-stop rule that has the rig dark, the
    /// show dark from the next frame out, the protected lights but as they are.
    /// Whether anything is to go out for it.
    pub fn dark_at_the_end(&self) -> bool {
        use dmx_out::DmxOut as _;
        let sends = self.dmx.get().is_some_and(|out| {
            let outputs = out.outputs();
            outputs.enabled && outputs.all().next().is_some()
        });
        // As the outlet has it: a disk that hangs may have the session's lock.
        if self.lights.on_stop() == light_safety::OnStop::Hold || !sends || self.lights.lights().is_none() {
            return false;
        }
        self.lights.set_safety(true, true);
        true
    }

    /// A freeze, if there is one, let go of; whether there was.
    fn let_freeze_go(&self) -> bool {
        if self.frozen.lock().unwrap_or_else(PoisonError::into_inner).take().is_none() {
            return false;
        }
        let tests = self.fixture_tests.lock().unwrap_or_else(PoisonError::into_inner).clone();
        self.hold_output(&tests);
        true
    }

    /// A freeze (STOP, STOP GROOVE) is a moment of the song it was
    /// pressed in: the transport starting (Studio's Play, a followed
    /// start, a setlist's) lets go of it, so the programmed show plays
    /// from the next frame. Held over a Play, a freeze taken in a dark
    /// moment kept the stage dark through every song after it, the show
    /// running unseen underneath. Called from the control loop
    /// ([`link_tick`](Self::link_tick)); whether it let go of one.
    pub(crate) fn let_freeze_go_on_play(&self) -> bool {
        use transport::Transport as _;
        let playing = self.transport.sent().playing;
        let was = self.played_when_looked.swap(playing, std::sync::atomic::Ordering::Relaxed);
        playing && !was && self.let_freeze_go()
    }

    /// What's held over the outlet: the frozen stage at its level, then
    /// the fixtures under test over it.
    fn hold_output(&self, tests: &playback::Tests) {
        let (tested, strobes) = if tests.fixtures.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            held_bytes(&show_import::pairing::rig(&self.project.state()), tests)
        };
        let frozen = self
            .frozen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(bytes, level)| frozen_at(bytes, *level))
            .unwrap_or_default();
        let under_test = tested.iter().map(|(universe, channel, _)| (*universe, *channel)).collect();
        self.lights.freeze(frozen);
        self.lights.hold_tested(tested, strobes, under_test);
    }
}

/// One step taken through [`Engine::run`]: the document's, or a paired
/// session's rig edit (the venue's files as they were before it, and the
/// venue's folder).
#[derive(Debug)]
enum Step {
    Project,
    Venue {
        dir: std::path::PathBuf,
        files: Vec<(&'static str, Option<String>)>,
    },
}

/// The steps undo and redo take, in order: a venue's rig edit is undone
/// when it's the last step taken, else undo is the document's.
#[derive(Debug, Default)]
pub(crate) struct VenueSteps {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// How many steps back undo reaches a venue's rig edit.
const VENUE_STEPS: usize = 256;

impl VenueSteps {
    /// A document step taken (`action`, run): an undo or redo of the
    /// document's moves its step across, anything else is new.
    pub(crate) fn project(&mut self, action: &actions::Action) {
        use project::HistoryAction;
        match action {
            actions::Action::History(HistoryAction::Undo) => {
                if matches!(self.undo.last(), Some(Step::Project)) {
                    self.undo.pop();
                }
                self.redo.push(Step::Project);
            }
            actions::Action::History(HistoryAction::Redo) => {
                if matches!(self.redo.last(), Some(Step::Project)) {
                    self.redo.pop();
                }
                self.push(Step::Project);
            }
            _ => {
                self.redo.clear();
                self.push(Step::Project);
            }
        }
    }

    fn push(&mut self, step: Step) {
        if self.undo.len() == VENUE_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(step);
    }
}

impl Engine {
    /// The venue read again (its files' stamps changed): the output, the
    /// stage, and the fixtures under test, held where they're patched now.
    fn rig_changed(&self, state: &project::ProjectState) {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).follow(state);
        // Its bytes are of the addresses before.
        self.let_freeze_go();
        self.hold_tested();
    }

    /// The fixtures under test held where they're patched now.
    fn hold_tested(&self) {
        // Kept while they're held again: one let go of meanwhile stays so.
        let tests = self.fixture_tests.lock().unwrap_or_else(PoisonError::into_inner);
        if !tests.fixtures.is_empty() {
            self.hold_output(&tests);
        }
    }

    /// A paired session's rig edit (`patch.*` but the venue's name and the
    /// bindings) applied to its venue's files, the light output and the
    /// stage following at once, one undo step; or an undo or redo of one.
    /// `None`: not one of these, for the document.
    pub(crate) fn run_venue_rig(&self, action: &actions::Action) -> Option<Result<Option<serde_json::Value>, actions::Refusal>> {
        use actions::{Action, Refusal};
        use project::HistoryAction;
        use show_import::pairing;
        match action {
            Action::History(HistoryAction::Undo | HistoryAction::Redo)
            | Action::Fixture(fixture::FixtureAction::AddType { .. } | fixture::FixtureAction::ReplaceType { .. }) => {}
            Action::Patch(edit) if !matches!(edit, patch::PatchAction::SetVenue { .. } | patch::PatchAction::SetBindings { .. }) => {}
            _ => return None,
        }
        let unreadable = |why: pairing::PairError| Refusal::PatchImport(patch::PatchImportError::Unreadable { why: why.to_string() });
        let mut guard = self.venue_steps.lock().unwrap_or_else(PoisonError::into_inner);
        let steps = &mut *guard;
        match action {
            Action::History(HistoryAction::Undo | HistoryAction::Redo) => {
                let undo = matches!(action, Action::History(HistoryAction::Undo));
                let (from, to) = if undo {
                    (&mut steps.undo, &mut steps.redo)
                } else {
                    (&mut steps.redo, &mut steps.undo)
                };
                let Some(Step::Venue { dir, files }) = from.last() else {
                    return None;
                };
                let back = (dir.clone(), files.clone());
                let now = match pairing::texts(&back.0, back.1.iter().map(|(name, _)| *name)) {
                    Ok(now) => now,
                    Err(why) => return Some(Err(unreadable(why))),
                };
                if let Err(why) = pairing::restore(&back.0, &back.1) {
                    return Some(Err(unreadable(why)));
                }
                from.pop();
                to.push(Step::Venue { dir: back.0, files: now });
                drop(guard);
                let state = self.project.state();
                self.rig_changed(&state);
                Some(Ok(None))
            }
            Action::Patch(edit) if !matches!(edit, patch::PatchAction::SetVenue { .. } | patch::PatchAction::SetBindings { .. }) => {
                let state = self.project.state();
                let link = pairing::link(&state)?.to_string();
                let ran = (|| {
                    let venue = pairing::read(&link, &state.show.profile).map_err(unreadable)?;
                    let after = venue.patch.apply(&venue.fixtures, edit).map_err(Refusal::Patch)?;
                    let (dir, files) = pairing::snapshot(&link).map_err(unreadable)?;
                    pairing::write_patch(&link, &venue.patch, &after).map_err(unreadable)?;
                    let files = changed_files(&dir, files);
                    if !files.is_empty() {
                        steps.redo.clear();
                        steps.push(Step::Venue { dir, files });
                    }
                    Ok(Some(serde_json::json!({ "venue": link })))
                })();
                drop(guard);
                if ran.is_ok() {
                    // The venue read again (its files' stamps changed): the
                    // output and the stage too.
                    self.rig_changed(&state);
                }
                Some(ran)
            }
            Action::Fixture(
                edit @ (fixture::FixtureAction::AddType { fixture_type } | fixture::FixtureAction::ReplaceType { fixture_type, .. }),
            ) => {
                let state = self.project.state();
                let link = pairing::link(&state)?.to_string();
                let replacing = match edit {
                    fixture::FixtureAction::ReplaceType { name, .. } => name.as_str(),
                    _ => fixture_type.name.as_str(),
                };
                let ran = (|| {
                    let venue = pairing::read(&link, &state.show.profile).map_err(unreadable)?;
                    let after = venue.fixtures.apply(edit).map_err(Refusal::Fixture)?;
                    // A fixture whose mode it no longer has would go dark.
                    venue.patch.check_library(&venue.fixtures, &after).map_err(Refusal::Patch)?;
                    let (dir, files) = pairing::snapshot(&link).map_err(unreadable)?;
                    pairing::write_type(&link, replacing, fixture_type).map_err(unreadable)?;
                    let files = changed_files(&dir, files);
                    if !files.is_empty() {
                        steps.redo.clear();
                        steps.push(Step::Venue { dir, files });
                    }
                    Ok(Some(serde_json::json!({ "venue": link })))
                })();
                drop(guard);
                if ran.is_ok() {
                    self.rig_changed(&state);
                }
                Some(ran)
            }
            _ => None,
        }
    }
}

/// Those of `before` (a venue's files before an edit) the edit changed: what
/// undo puts back. The others may be changed since by what isn't a step (a
/// focus point moved), and stay.
fn changed_files(dir: &std::path::Path, before: show_import::pairing::RigFiles) -> show_import::pairing::RigFiles {
    before
        .into_iter()
        .filter(|(name, text)| std::fs::read_to_string(dir.join(name)).ok() != *text)
        .collect()
}

impl Engine {
    /// Lay the effect library in `folder` (the user's effects over the
    /// shipped ones, `<studio data>/lighting/effects`) under every show,
    /// and answer `effect_library.*` from it. Replaces any before. A
    /// thread of its own watches the folder ([`EFFECTS_LOOK_EVERY`]): a
    /// file edited by hand plays within about a tenth of a second.
    pub fn open_effect_library(&self, folder: &std::path::Path) {
        let library = Arc::new(Traced(effect_library_folder::FolderLibrary::new(folder)));
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).effect_library = Some(library.clone());
        self.effect_library_changed();
        let (mix, project) = (Arc::downgrade(&self.mix), self.project.clone());
        // The watcher holds the project, which holds most of the engine: it
        // can't tell the engine is gone from `mix` alone, so the engine says so.
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        *self.effect_watch.lock().unwrap_or_else(PoisonError::into_inner) = Some(WatchStop(stop.clone()));
        let watching = std::thread::Builder::new()
            .name("effect library watch".into())
            .spawn(move || watch_effect_library(&mix, &project, &library, &stop));
        if let Err(why) = watching {
            tracing::warn!(%why, "the effect library's folder isn't watched: hand edits play at the report timer");
        }
    }

    /// What changed in the effect library's folder (a file edited by
    /// hand) read, and the stage made again when anything did. It only
    /// stats the folder: call it on the control side, a frame tick or the
    /// report timer.
    pub fn follow_effect_library(&self) {
        let library = self.mix.lock().unwrap_or_else(PoisonError::into_inner).effect_library.clone();
        if library.is_some_and(|library| !library.0.poll().is_empty()) {
            self.effect_library_changed();
        }
    }

    fn effect_library_changed(&self) {
        effect_library_changed(&self.mix, &self.project);
    }
}

/// How often the effect library's folder is looked at for hand edits.
pub const EFFECTS_LOOK_EVERY: std::time::Duration = std::time::Duration::from_millis(40);

fn effect_library_changed(mix: &Mutex<Mix>, project: &ProjectRef) {
    let state = project.state();
    let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
    mix.effects_changed += 1;
    mix.follow(&state);
    let ahead = mix.cooked_ahead.clone();
    drop(mix);
    // The songs built ahead that play what changed, built again (off the
    // mix's lock: building one reads the library through it).
    if let Some(ahead) = ahead {
        ahead.cook_again();
    }
}

/// Stops [`watch_effect_library`] when dropped: with the engine, or when
/// another library is opened in its place.
pub(crate) struct WatchStop(Arc<std::sync::atomic::AtomicBool>);

impl Drop for WatchStop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Look at `library`'s folder every [`EFFECTS_LOOK_EVERY`] (it only stats
/// it), making the stage again when a file changed, until the engine is
/// gone or another library is opened.
fn watch_effect_library(
    mix: &std::sync::Weak<Mutex<Mix>>,
    project: &ProjectRef,
    library: &Arc<Traced<effect_library_folder::FolderLibrary>>,
    stop: &std::sync::atomic::AtomicBool,
) {
    loop {
        std::thread::sleep(EFFECTS_LOOK_EVERY);
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let Some(mix) = mix.upgrade() else { return };
        let current = mix.lock().unwrap_or_else(PoisonError::into_inner).effect_library.clone();
        if !current.is_some_and(|current| Arc::ptr_eq(&current, library)) {
            return;
        }
        if !library.0.poll().is_empty() {
            effect_library_changed(&mix, project);
        }
    }
}

#[cfg(test)]
mod freezing {
    use super::{Frozen, frozen_at};

    #[test]
    fn a_frozen_stage_scales_its_intensities_and_holds_the_rest() {
        let bytes = [
            Frozen {
                universe: 1,
                channel: 0,
                byte: 200,
                scales: true,
            },
            Frozen {
                universe: 1,
                channel: 1,
                byte: 90,
                scales: false,
            },
        ];
        assert_eq!(frozen_at(&bytes, 1.0), vec![(1, 0, 200), (1, 1, 90)], "held as it was");
        assert_eq!(
            frozen_at(&bytes, 0.5),
            vec![(1, 0, 100), (1, 1, 90)],
            "dimmer halved, pan where it was"
        );
        assert_eq!(frozen_at(&bytes, 0.0), vec![(1, 0, 0), (1, 1, 90)], "dark");
    }
}

/// [`Engine::hold_lighting_builds`]'s guard: dropped, the show builds if a
/// change came while held.
/// Its presses read the project once between them (`PressReads`).
pub struct LightingHold {
    _built: lighting_item_player::Hold,
    reads: std::sync::Arc<Mutex<PressReads>>,
}

impl Drop for LightingHold {
    fn drop(&mut self) {
        let mut held = self.reads.lock().unwrap_or_else(PoisonError::into_inner);
        held.depth = held.depth.saturating_sub(1);
        if held.depth == 0 {
            held.reads = None;
        }
    }
}

/// The batches of presses held, and what they read of the project.
#[derive(Default)]
pub struct PressReads {
    depth: u32,
    reads: Option<std::sync::Arc<PressRead>>,
}

/// What a desk press reads of the project.
pub(crate) struct PressRead {
    desk: playback::Desk,
    starts: std::sync::Arc<std::collections::BTreeMap<playback::ColumnId, Vec<f64>>>,
    tempo: tempo_map::TempoMap,
}
