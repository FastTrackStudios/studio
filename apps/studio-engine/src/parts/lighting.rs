//! Lighting: the cue list by hand, the lights now, and where DMX goes.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use account::Accounts as _;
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
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let next = self.project.state().show.hand(lighting.hand(), *hand).map_err(Refusal::from)?;
                lighting.take_hand(next);
                Ok(answer(serde_json::to_value(next)))
            }
            // Where the lights go out (WIRING.md 2): refused as not served
            // when no DMX output is configured.
            Action::DmxOutput(output) => match self.dmx_out() {
                Some(out) => {
                    use dmx_out::DmxOut as _;
                    out.execute(output.clone()).map(|()| None).map_err(Refusal::from)
                }
                None => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
            },
            Action::DmxOutputRead(read) => match (self.dmx_out(), read) {
                (Some(out), dmx_out::OutputRead::ListOutputs) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.outputs())))
                }
                (Some(out), dmx_out::OutputRead::OutputStatus) => {
                    use dmx_out::DmxOut as _;
                    Ok(answer(serde_json::to_value(out.status())))
                }
                (None, _) => Err(Refusal::Action(actions::ActionError::NotServed { name: action.name().to_string() })),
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
            Action::Playback(press) => {
                let lighting = self.mix.lock().unwrap_or_else(PoisonError::into_inner).lighting.clone();
                let desk = self.project.state().show.desk.clone();
                let by = playback::Owner::Hand { by: format!("person {}", request.by.person.0) };
                let next = self.live_now(&lighting).apply(&desk, press, &by, self.playhead()).map_err(Refusal::Playback)?;
                lighting.set_live(next.clone());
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
            Action::PatchImport(patch::PatchImport::ImportVenue { venue, profile }) => {
                Ok(answer(Ok(self.import_venue(request.by, venue, profile.as_deref()).map_err(Refusal::PatchImport)?)))
            }
            // Where the drums hit, from the session's markers.
            Action::LightingItemRead(lighting_item::LightingItemRead::DrumHits) => {
                let project = self.project.state();
                Ok(answer(serde_json::to_value(drum_hits::hits(&project.marks, &project.tempo))))
            }
            // What a lighting item plays that no press of the desk could.
            Action::LightingItemRead(lighting_item::LightingItemRead::Unreachable { item }) => {
                let project = self.project.state();
                let found = project.items.get(*item).ok_or(Refusal::LightingItem(lighting_item::LightingItemError::NoSuchItem { id: *item }))?;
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
        let library = light_show::contract::library_from_contract(&project.show.library).map(|(profile, _)| profile.effects).unwrap_or_default();
        let effects: Vec<(String, bool)> = library.iter().map(|(name, recipe)| (name.clone(), recipe.timing.once)).collect();
        // Each group's FX column only what its fixtures can show.
        let needs = |name: &str| {
            let (moves, beam, strobe) = library.get(name).map(show_cook::items::effect_needs).unwrap_or_default();
            desk_items::Needs { moves, beam, strobe }
        };
        let scenes: Vec<String> = project.show.library.scenes.keys().cloned().collect();
        let made = desk_items::starting_desk_needing(&project.patch, &project.fixtures, &project.show.palettes, &effects, &needs, &scenes);
        let mut actions: Vec<ProjectAction> = made.palettes.iter().map(|palette| ProjectAction::Palette(palette::PaletteAction::AddPalette { palette: palette.clone() })).collect();
        // Its hits' scenes (a colour at full) into the library, with it.
        if !made.scenes.is_empty() {
            let mut library = project.show.library.clone();
            for (name, palettes) in &made.scenes {
                library.scenes.insert(name.clone(), show::Json(serde_json::to_string(palettes).expect("palettes serialize")));
            }
            actions.push(ProjectAction::Show(show::ShowAction::SetLibrary { library }));
        }
        let desk = if refresh { desk_items::refreshed(&project.show.desk, &made.desk) } else { made.desk.clone() };
        let before: std::collections::BTreeMap<u32, usize> = project.show.desk.columns.iter().map(|c| (c.id.0, c.entries.len())).collect();
        actions.extend(project.show.desk.actions_to(&desk).into_iter().map(ProjectAction::Desk));
        let name = if refresh { "desk_convert.refresh_desk" } else { "desk_convert.desk_from_rig" };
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
        let read: Vec<lighting_item::LightingItem> = lighting.iter().filter_map(|item| lighting_item::LightingItem::from_data(&item.data)).collect();
        if read.len() != lighting.len() {
            return Err(actions::Refusal::LightingItem(lighting_item::LightingItemError::NotLighting { id: lighting.iter().find(|i| lighting_item::LightingItem::from_data(&i.data).is_none()).map_or(item::ItemId(0), |i| i.id) }));
        }
        let converted = desk_items::convert(&read, &project.show.palettes);
        let mut actions: Vec<ProjectAction> = converted.palettes.iter().map(|palette| ProjectAction::Palette(palette::PaletteAction::AddPalette { palette: palette.clone() })).collect();
        actions.extend(project.show.desk.actions_to(&converted.desk).into_iter().map(ProjectAction::Desk));
        let mut presses = 0;
        let mut left = 0;
        for (item, lit) in lighting.iter().zip(&converted.items) {
            presses += lit.clips.values().filter(|c| matches!(c.content, lighting_item::ClipContent::Press { .. })).count();
            left += desk_items::unreachable(lit, &converted.desk).len();
            actions.push(ProjectAction::Item(item::ItemAction::SetItemData { id: item.id, data: lit.to_data() }));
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
        // A venue folder by its path (an installed Studio's way), else by
        // name among the lighting data's venues, where a checkout has them.
        let venues = lighting_data::root().join("data/venues");
        let dir = [std::path::PathBuf::from(venue), venues.join(venue)].into_iter().find(|dir| dir.join("fixtures.json").is_file()).ok_or_else(|| {
            let mut known: Vec<String> = std::fs::read_dir(&venues).into_iter().flatten().flatten().filter(|e| e.path().join("fixtures.json").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            known.sort();
            let known = if known.is_empty() { "none here by name: give the venue folder's path".to_string() } else { known.join(", ") };
            E::NoVenue { venue: venue.to_string(), known }
        })?;
        // The fixture types and the default profile Studio carries in
        // itself, so an installed one reads a venue as a checkout does.
        let profile_text = match profile {
            Some(path) => std::fs::read_to_string(path).map_err(|why| E::Unreadable { why: format!("{path}: {why}") })?,
            None => lighting_data::IGNITION_PROFILE.to_string(),
        };
        let documents = light_fixture::Library::from_texts(lighting_data::FIXTURES, lighting_data::ALIASES);
        let imported = show_cook::stage::venue_project_text(&dir, &profile_text, &documents).map_err(|why| E::Unreadable { why: why.to_string() })?;
        if imported.patch.fixtures().next().is_none() {
            return Err(E::NothingPatched);
        }
        let made = show_import::venue::venue_actions(&self.project.state(), &imported).map_err(|why| E::Unreadable { why: why.to_string() })?;
        self.project.execute_all(made.actions).map_err(|why| E::Unreadable { why: why.to_string() })?;
        self.record(by, vec!["patch_import.import_venue".to_string()], None);
        let (patch, _) = imported.patch.buildable();
        let notes = made.notes;
        Ok(serde_json::json!({
            "venue": patch.venue,
            "fixtures": patch.fixtures().count(),
            "types": imported.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>(),
            "groups": patch.groups().iter().map(|g| serde_json::json!({ "name": g.name, "count": g.chans.len() })).collect::<Vec<_>>(),
            "focus_points": patch.focus_points().iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "roles": patch.bindings().roles.keys().collect::<Vec<_>>(),
            "palettes": made.palettes,
            "library": if made.library { "the profile's effects, looks and tricks" } else { "the show's own, kept" },
            "notes": notes,
            "left_out": imported.unknown.iter().map(|(chan, maker, model)| serde_json::json!({ "chan": chan, "maker": maker, "model": model })).collect::<Vec<_>>(),
        }))
    }

    /// The desk live at the playhead: a hold whose column's next clip has
    /// come (or whose bars have run out) dropped, and the desk kept so
    /// (#1149 step 5), so what's read and what's pressed next agree with
    /// what plays.
    fn live_now(&self, lighting: &lighting_item_player::LightingSource) -> playback::Live {
        let project = self.project.state();
        let items: Vec<item::Item> = project.items.all().iter().filter(|item| item.kind == lighting_item::KIND).cloned().collect();
        let live = lighting.live();
        let now = desk_items::expire(&live, &items, &project.tempo, self.playhead());
        if now != live {
            lighting.set_live(now.clone());
        }
        now
    }

    /// `read` answered from the lights the outlet last published: none
    /// when the project has no lighting (no universe published).
    fn lights_read(&self, read: lights::LightsRead) -> Option<serde_json::Value> {
        let sent = self.lights()?;
        let project = self.project.state();
        let answer = |value: Result<serde_json::Value, serde_json::Error>| value.expect("our own values serialize");
        match read {
            lights::LightsRead::Frame { universe, bytes } => {
                let readings = stage_picture::readings(&project.patch, &project.fixtures, |n| sent.universe(n));
                let groups = project.patch.groups();
                let fixtures = readings
                    .into_iter()
                    .filter(|reading| universe.is_none_or(|u| reading.address.is_some_and(|(at, _)| at == u)))
                    .map(|reading| lights::FixtureLight {
                        chan: reading.fixture.chan,
                        groups: groups.iter().filter(|group| group.chans.contains(&reading.fixture.chan)).map(|group| group.name.clone()).collect(),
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
                    sent.numbers.iter().zip(&sent.levels).filter(|(n, _)| **n != 0 && universe.is_none_or(|u| u == **n)).map(|(n, levels)| lights::UniverseBytes { universe: *n, bytes: levels.to_vec() }).collect()
                } else {
                    Vec::new()
                };
                Some(answer(serde_json::to_value(lights::LightsFrame { fixtures, universes })))
            }
            lights::LightsRead::Picture { width, height } => {
                use base64::Engine as _;
                let picture = stage_picture::picture(&project.patch, &project.fixtures, |n| sent.universe(n));
                let png = stage_picture::png(&picture, (width, height));
                Some(answer(serde_json::to_value(lights::StagePng { width, height, png_base64: base64::engine::general_purpose::STANDARD.encode(png) })))
            }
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

    /// Offer the lighting outlet's universes to the DMX output now, stamped
    /// `at` seconds (what the forwarding thread does a few dozen times a
    /// second). Whether there was anything to offer.
    pub fn send_lights(&self, at: f64) -> bool {
        let offered = self.lights.lights().is_some() && self.dmx.get().is_some();
        dmx_outlet::forward_once(&self.lights, &self.dmx, at);
        offered
    }
}
