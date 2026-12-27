//! What Studio's browser shows (the shared `browser`, Logic's): the
//! selected track's Signal rig, walked module, slot, preset; the plug-ins
//! installed, effects and instruments, each opening on its presets; the
//! Songs folder, folder by folder; the sessions opened lately. Loading a
//! rig's preset puts it on the patch playing, as Signal Live does, as one
//! edit; a plug-in's + puts it on the selected track; its preset loads into
//! the track's own of it, or adds it with that preset.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use browser::{Act, Item, Kind, Library, Source};
use dioxus::prelude::*;
use signal_performance::{Profile, RigFiles, layout};
use track::TrackId;

use crate::screen::Screen;

/// The sources, by id.
pub const RIG: &str = "rig";
pub const PLUGINS: &str = "plugins";
pub const FILES: &str = "files";
pub const SESSIONS: &str = "sessions";

/// What a rig's place holds after its module: its module presets
/// (`MODULE_PRESET` + name) and its slots (`SLOT` + name); in a slot, its
/// kind's presets (`BLOCK_PRESET` + name).
const MODULE_PRESET: &str = "module-preset:";
const SLOT: &str = "slot:";
const BLOCK_PRESET: &str = "block-preset:";

/// The plug-ins' place: effects or instruments (`EFFECTS`, `INSTRUMENTS`),
/// then a plug-in (`PLUGIN` + its id, as `plugin-host` writes it:
/// `clap:com.fabfilter.pro-q.4`), then its presets (`PRESET` + the
/// preset's id).
const EFFECTS: &str = "effects";
const INSTRUMENTS: &str = "instruments";
pub const PLUGIN: &str = "plugin:";
const PRESET: &str = "preset:";

/// The plug-ins' acts.
const SAVE_PRESET: &str = "save-preset";
const RENAME_PRESET: &str = "rename-preset";
const DELETE_PRESET: &str = "delete-preset";

/// One plug-in, in every format it was found in.
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    pub name: String,
    pub vendor: String,
    pub instrument: bool,
    /// Its ids, the format it's added in first (CLAP, VST3, AU, the rest).
    pub ids: Vec<String>,
    /// The formats, as its tags say them.
    pub formats: Vec<String>,
}

impl Plugin {
    /// What its row is: its first id.
    fn id(&self) -> String {
        format!("{PLUGIN}{}", self.ids.first().cloned().unwrap_or_default())
    }

    fn is(&self, processor: &str) -> bool {
        self.ids.iter().any(|id| id == processor)
    }
}

/// The order formats are added in.
fn format_rank(format: &str) -> usize {
    ["clap", "vst3", "au"]
        .iter()
        .position(|each| format.eq_ignore_ascii_case(each))
        .unwrap_or(3)
}

/// `found` (each plug-in once per format: `(id, name, vendor, instrument)`)
/// as plug-ins, each once whatever its formats, by name.
#[must_use]
pub fn plugins_of(found: impl IntoIterator<Item = (String, String, String, bool)>) -> Vec<Plugin> {
    let mut out: Vec<Plugin> = Vec::new();
    for (id, name, vendor, instrument) in found {
        let format = id.split(':').next().unwrap_or_default().to_owned();
        match out
            .iter_mut()
            .find(|plugin| plugin.name.eq_ignore_ascii_case(&name) && plugin.vendor.eq_ignore_ascii_case(&vendor))
        {
            Some(plugin) => {
                plugin.ids.push(id);
                plugin.formats.push(format.to_uppercase());
                plugin.instrument |= instrument;
            }
            None => out.push(Plugin {
                name,
                vendor,
                instrument,
                ids: vec![id],
                formats: vec![format.to_uppercase()],
            }),
        }
    }
    for plugin in &mut out {
        plugin.ids.sort_by_key(|id| format_rank(id.split(':').next().unwrap_or_default()));
        plugin.formats.sort_by_key(|format| format_rank(format));
        plugin.formats.dedup();
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// The plug-ins' tree at `path`: effects and instruments; the plug-ins of
/// one; a plug-in's presets (`presets`, every block preset). `live` is
/// what's on the selected track (processor ids).
fn plugin_items(plugins: &[Plugin], presets: &[signal::BlockPreset], live: &[String], path: &[String]) -> Vec<Item> {
    if let Some(plugin) = path
        .last()
        .and_then(|step| step.strip_prefix(PLUGIN))
        .and_then(|id| plugins.iter().find(|plugin| plugin.is(id)))
    {
        return presets
            .iter()
            .filter(|preset| plugin.is(&preset.block.kind.processor().to_string()))
            .map(|preset| Item {
                id: format!("{PRESET}{}", preset.id.0),
                name: preset.name.clone(),
                kind: Kind::Preset,
                detail: plugin.name.clone(),
                tags: vec![plugin.name.clone()],
                ..Item::default()
            })
            .collect();
    }
    let item = |plugin: &Plugin| Item {
        id: plugin.id(),
        name: plugin.name.clone(),
        kind: Kind::Plugin,
        detail: plugin.vendor.clone(),
        tags: std::iter::once(plugin.vendor.clone())
            .chain(plugin.formats.iter().cloned())
            .filter(|tag| !tag.is_empty())
            .collect(),
        opens: true,
        adds: true,
        live: plugin.ids.iter().any(|id| live.contains(id)),
        ..Item::default()
    };
    match path {
        [] => [(EFFECTS, "Effects", false), (INSTRUMENTS, "Instruments", true)]
            .into_iter()
            .map(|(id, name, instrument)| Item {
                id: id.to_owned(),
                name: name.to_owned(),
                kind: Kind::Folder,
                detail: format!("{}", plugins.iter().filter(|plugin| plugin.instrument == instrument).count()),
                opens: true,
                ..Item::default()
            })
            .collect(),
        [group] => plugins
            .iter()
            .filter(|plugin| plugin.instrument == (group == INSTRUMENTS))
            .map(item)
            .collect(),
        _ => Vec::new(),
    }
}

/// The audio files the Files source lists.
const AUDIO: &[&str] = &[
    "wav", "wave", "bwf", "aif", "aiff", "flac", "mp3", "ogg", "oga", "m4a", "mid", "midi", "rf64", "w64",
];

/// Studio's library, read from the window's screen as it is when asked.
pub struct StudioLibrary {
    pub screen: Screen,
}

impl StudioLibrary {
    /// The selected track and the rig on it.
    fn rig(&self) -> Option<(TrackId, Profile)> {
        let track = self.screen.timeline.peek().presence.tracks.first().copied()?;
        studio_engine::rig::profile_on(&self.screen.project.peek(), track).map(|profile| (track, profile))
    }

    /// Its preset files, under Signal's home.
    fn files(profile: &Profile) -> Arc<dyn RigFiles> {
        let home = studio_assembly::rig::home();
        studio_assembly::rig::files(&home, studio_assembly::rig::profile_path(&home, &profile.name))
    }

    /// The plug-ins the engine's host found.
    fn plugins(&self) -> Vec<Plugin> {
        let Some(hub) = &self.screen.platform.hub else { return Vec::new() };
        let found = hub.borrow().engine().installed_plugins();
        plugins_of(
            found
                .into_iter()
                .map(|plugin| (plugin.id.to_string(), plugin.name, plugin.vendor, plugin.instrument)),
        )
    }

    /// The selected track, and each block on it: its layer, its id, its
    /// processor.
    fn track_blocks(&self) -> Option<(TrackId, Vec<(String, String, String)>)> {
        let track = self.screen.timeline.peek().presence.tracks.first().copied()?;
        let project = self.screen.project.peek();
        let blocks = project
            .effects
            .chain(effect_chains::Owner::Track(track))
            .map(|chain| {
                chain
                    .lanes
                    .iter()
                    .flat_map(|lane| {
                        lane.blocks
                            .iter()
                            .map(|block| (lane.name.clone(), block.id.clone(), block.kind.processor().to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some((track, blocks))
    }

    /// The plug-in a path is in.
    fn plugin_at(&self, path: &[String]) -> Option<Plugin> {
        let id = path.iter().rev().find_map(|step| step.strip_prefix(PLUGIN))?;
        self.plugins().into_iter().find(|plugin| plugin.is(id))
    }

    /// The block preset `id`.
    fn block_preset(&self, id: &str) -> Option<signal::BlockPreset> {
        self.screen.presets.peek().blocks.iter().find(|preset| preset.id.0 == id).cloned()
    }

    /// `block` added at the end of the selected track's chain.
    fn add_to_track(&self, track: TrackId, mut block: signal::Block) {
        let project = self.screen.project.peek().clone();
        block.id = project.next_block().to_string();
        let added = project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(track),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.to_owned(),
                block,
                at: None,
            },
        });
        let actions = mixer_view_model::loaded(&project, vec![added]);
        self.screen.run(timeline_view_model::Edit::Together(actions));
    }

    /// Resolve browser rows against the Songs folder.
    fn media_paths(&self, source: &str, files: &[(Vec<String>, Item)]) -> Vec<PathBuf> {
        let Some(root) = self.songs().filter(|_| source == FILES) else {
            return Vec::new();
        };
        files
            .iter()
            .map(|(path, item)| path.iter().fold(root.clone(), |dir, step| dir.join(step)).join(&item.id))
            .collect()
    }

    fn songs(&self) -> Option<PathBuf> {
        self.screen.platform.home.as_ref().map(|home| home.songs.clone())
    }

    /// `profile`'s playing patch, changed by `change`, written back as one
    /// edit of `track`'s rig.
    pub(crate) fn edit_playing(&self, track: TrackId, mut profile: Profile, change: impl FnOnce(&mut signal::Chain) -> Result<(), String>) {
        let playing = profile.playing.clone();
        let Some(patch) = profile
            .stacks
            .iter_mut()
            .find(|stack| stack.id == playing.stack)
            .and_then(|stack| stack.patches.iter_mut().find(|patch| patch.id == playing.patch))
        else {
            tracing::warn!("browser: the rig has no patch playing");
            return;
        };
        if let Err(why) = change(&mut patch.chain) {
            tracing::warn!(%why, "browser: the preset didn't load");
            return;
        }
        // The project let go of before the edit runs, which writes it.
        let edit = studio_engine::rig::profile_edit(&self.screen.project.peek(), track, &profile);
        match edit {
            Some(edit) => self.screen.run_action(actions::Action::Effects(edit)),
            None => tracing::warn!("browser: the track holds no rig"),
        }
    }
}

/// A rig's modules as laid out (its own, else the guitar's).
fn modules(profile: &Profile) -> Vec<layout::Module> {
    if profile.layout.is_empty() {
        layout::guitar()
    } else {
        profile.layout.clone()
    }
}

/// The rig's tree at `path`: its modules; a module's presets and slots; a
/// slot's kind's presets.
fn rig_items(profile: &Profile, files: &dyn RigFiles, path: &[String]) -> Vec<Item> {
    let laid = modules(profile);
    let in_patch = playing_blocks(profile);
    match path {
        [] => laid
            .iter()
            .map(|module| Item {
                id: module.name.clone(),
                name: module.name.clone(),
                kind: Kind::Module,
                detail: format!("{} slots", module.slots.len()),
                opens: true,
                colour: Some(module.colour.clone()),
                ..Item::default()
            })
            .collect(),
        [module] => {
            let Some(module) = laid.iter().find(|each| &each.name == module) else {
                return Vec::new();
            };
            let presets = files.module_presets(&module.name).into_iter().map(|name| Item {
                id: format!("{MODULE_PRESET}{name}"),
                name,
                kind: Kind::Preset,
                detail: "Module preset".to_owned(),
                tags: vec![module.name.clone()],
                colour: Some(module.colour.clone()),
                ..Item::default()
            });
            let slots = module.slots.iter().map(|slot| Item {
                id: format!("{SLOT}{}", slot.name),
                name: slot.name.clone(),
                kind: Kind::Slot,
                detail: slot.kind.clone(),
                opens: true,
                live: slot.blocks.iter().any(|block| in_patch.contains(block)),
                colour: Some(module.colour.clone()),
                ..Item::default()
            });
            presets.chain(slots).collect()
        }
        [module, slot] => {
            let Some(slot) = laid
                .iter()
                .find(|each| &each.name == module)
                .and_then(|module| module.slots.iter().find(|each| format!("{SLOT}{}", each.name) == *slot))
            else {
                return Vec::new();
            };
            files
                .presets(&slot.kind)
                .into_iter()
                .map(|name| Item {
                    id: format!("{BLOCK_PRESET}{name}"),
                    name,
                    kind: Kind::Preset,
                    detail: slot.kind.clone(),
                    tags: vec![slot.kind.clone()],
                    ..Item::default()
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// `id` (`clap:com.fabfilter.pro-q.4`) as the processor a block names.
fn plugin_id(id: &str) -> Option<plugin_host::PluginId> {
    plugin_host::PluginId::parse(id).ok()
}

/// The blocks of the patch playing, by id.
fn playing_blocks(profile: &Profile) -> Vec<String> {
    let playing = &profile.playing;
    profile
        .stacks
        .iter()
        .find(|stack| stack.id == playing.stack)
        .and_then(|stack| stack.patches.iter().find(|patch| patch.id == playing.patch))
        .map(|patch| {
            patch
                .chain
                .lanes
                .iter()
                .flat_map(|lane| lane.blocks.iter().map(|block| block.id.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// What's in `dir`, as the Files source shows it: its folders (a session's
/// folder is a session), then its audio files.
pub(crate) fn folder_items(dir: &Path) -> Vec<Item> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<(String, PathBuf)> = read
        .filter_map(Result::ok)
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    entries.sort_by_key(|(name, _)| name.to_lowercase());
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for (name, path) in entries {
        if path.is_dir() {
            let session = is_session(&path);
            folders.push(Item {
                id: name.clone(),
                name,
                kind: if session { Kind::Session } else { Kind::Folder },
                opens: !session,
                detail: if session { "Session".to_owned() } else { String::new() },
                ..Item::default()
            });
        } else if let Some(ext) = path.extension().and_then(|ext| ext.to_str()).map(str::to_lowercase)
            && AUDIO.contains(&ext.as_str())
        {
            files.push(Item {
                id: name.clone(),
                name,
                kind: Kind::Audio,
                detail: ext.to_uppercase(),
                tags: vec!["Audio".to_owned()],
                ..Item::default()
            });
        }
    }
    folders.extend(files);
    folders
}

/// A folder holding a `.session` file is a session.
fn is_session(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|read| {
        read.filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "session"))
    })
}

impl Library for StudioLibrary {
    fn sources(&self) -> Vec<Source> {
        let mut out = Vec::new();
        if let Some((_, profile)) = self.rig() {
            out.push(Source {
                id: RIG.to_owned(),
                name: profile.name,
                kind: Kind::Rig,
            });
        }
        out.push(Source {
            id: PLUGINS.to_owned(),
            name: "Plug-ins".to_owned(),
            kind: Kind::Plugin,
        });
        out.push(Source {
            id: FILES.to_owned(),
            name: "Songs".to_owned(),
            kind: Kind::Folder,
        });
        out.push(Source {
            id: SESSIONS.to_owned(),
            name: "Recent".to_owned(),
            kind: Kind::Session,
        });
        out
    }

    fn items(&self, source: &str, path: &[String]) -> Vec<Item> {
        match source {
            RIG => self
                .rig()
                .map(|(_, profile)| rig_items(&profile, Self::files(&profile).as_ref(), path))
                .unwrap_or_default(),
            PLUGINS => {
                let live = self
                    .track_blocks()
                    .map(|(_, blocks)| blocks.into_iter().map(|(_, _, processor)| processor).collect::<Vec<_>>())
                    .unwrap_or_default();
                plugin_items(&self.plugins(), &self.screen.presets.peek().blocks, &live, path)
            }
            FILES => self
                .songs()
                .map(|songs| folder_items(&path.iter().fold(songs, |dir, step| dir.join(step))))
                .unwrap_or_default(),
            SESSIONS if path.is_empty() => crate::launcher::recent_sessions(&self.screen)
                .into_iter()
                .map(|(title, path)| Item {
                    id: path.clone(),
                    name: title,
                    kind: Kind::Session,
                    detail: path,
                    ..Item::default()
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn audition(&self, source: &str, path: &[String], item: &Item) {
        if source == FILES
            && item.kind == Kind::Audio
            && let Some(root) = self.songs()
        {
            crate::insert_media::preview::hear(&self.screen, path.iter().fold(root, |dir, step| dir.join(step)).join(&item.id));
        }
    }
    fn press_files(&self, source: &str, files: &[(Vec<String>, Item)]) {
        *self.screen.held_files.borrow_mut() = self.media_paths(source, files);
    }
    fn load_files(&self, source: &str, files: &[(Vec<String>, Item)], separate: bool) {
        let paths = self.media_paths(source, files);
        if !paths.is_empty() {
            crate::insert_media::at_cursor(&self.screen, paths, separate, false)
        }
    }
    fn load(&self, source: &str, path: &[String], item: &Item) {
        match (source, item.kind) {
            (RIG, Kind::Preset) => {
                let Some((track, profile)) = self.rig() else { return };
                let files = Self::files(&profile);
                if let Some(name) = item.id.strip_prefix(MODULE_PRESET) {
                    let Some(module) = path.first() else { return };
                    match files.load_module_preset(module, name) {
                        Ok(preset) => self.edit_playing(track, profile, |chain| {
                            signal_live_view::library::apply_module(chain, &preset);
                            Ok(())
                        }),
                        Err(why) => tracing::warn!(?why, "browser: the module preset didn't read"),
                    }
                } else if let Some(name) = item.id.strip_prefix(BLOCK_PRESET) {
                    let kind = item.detail.clone();
                    match files.load_preset(&kind, name) {
                        Ok(preset) => self.edit_playing(track, profile, |chain| {
                            signal_live_view::library::apply_block(chain, &kind, &preset, None).map(|_| ())
                        }),
                        Err(why) => tracing::warn!(?why, "browser: the block preset didn't read"),
                    }
                }
            }
            (PLUGINS, Kind::Plugin) => {
                let Some((track, _)) = self.track_blocks() else {
                    return tracing::info!("browser: no track selected to add a plug-in to");
                };
                let Some(plugin) = self.plugin_at(std::slice::from_ref(&item.id)) else {
                    return;
                };
                let Some(id) = plugin.ids.first().and_then(|id| plugin_id(id)) else {
                    return;
                };
                self.add_to_track(
                    track,
                    signal::Block::new("", signal::BlockKind::from_processor(&id, plugin.name.clone())),
                );
            }
            (PLUGINS, Kind::Preset) => {
                let Some((track, blocks)) = self.track_blocks() else { return };
                let Some(preset) = item.id.strip_prefix(PRESET).and_then(|id| self.block_preset(id)) else {
                    return;
                };
                let Some(plugin) = self.plugin_at(path) else { return };
                // Into the track's own of it; else it, added, with this preset.
                match blocks.iter().find(|(_, _, processor)| plugin.is(processor)) {
                    Some((layer, block, _)) => self
                        .screen
                        .run_action(actions::Action::Presets(signal::PresetAction::LoadBlockPreset {
                            id: preset.id.clone(),
                            owner: signal::Owner::Track(track.0),
                            layer: layer.clone(),
                            block: block.clone(),
                        })),
                    None => self.add_to_track(track, preset.block),
                }
            }
            (FILES, Kind::Audio) => {
                if let Some(root) = self.songs() {
                    let file = path.iter().fold(root, |dir, step| dir.join(step)).join(&item.id);
                    crate::insert_media::at_cursor(&self.screen, vec![file], false, false);
                }
            }
            (FILES, Kind::Session) => {
                if let Some(songs) = self.songs() {
                    let at = path.iter().fold(songs, |dir, step| dir.join(step)).join(&item.id);
                    crate::launcher::press_open(&self.screen, &at.to_string_lossy());
                }
            }
            (SESSIONS, Kind::Session) => crate::launcher::press_open(&self.screen, &item.id),
            _ => tracing::info!(item = %item.name, "browser: loading this kind isn't in yet"),
        }
    }

    fn acts(&self, source: &str, path: &[String], picked: Option<&Item>) -> Vec<Act> {
        if source != PLUGINS {
            return Vec::new();
        }
        match picked {
            Some(item) if item.kind == Kind::Preset => vec![
                Act {
                    id: RENAME_PRESET.to_owned(),
                    label: "Rename".to_owned(),
                    asks: Some(item.name.clone()),
                },
                Act {
                    id: DELETE_PRESET.to_owned(),
                    label: "Delete".to_owned(),
                    asks: None,
                },
            ],
            Some(_) => Vec::new(),
            // At a plug-in's presets, with it on the selected track: keep
            // what it holds now as a preset.
            None => {
                let Some(plugin) = self.plugin_at(path) else { return Vec::new() };
                let on_track = self
                    .track_blocks()
                    .is_some_and(|(_, blocks)| blocks.iter().any(|(_, _, processor)| plugin.is(processor)));
                if !on_track {
                    return Vec::new();
                }
                let made = self
                    .screen
                    .presets
                    .peek()
                    .blocks
                    .iter()
                    .filter(|preset| plugin.is(&preset.block.kind.processor().to_string()))
                    .count();
                vec![Act {
                    id: SAVE_PRESET.to_owned(),
                    label: "Save Preset".to_owned(),
                    asks: Some(format!("{} {}", plugin.name, made + 1)),
                }]
            }
        }
    }

    fn act(&self, source: &str, path: &[String], picked: Option<&Item>, act: &str, name: Option<String>) {
        if source != PLUGINS {
            return;
        }
        let preset = picked
            .and_then(|item| item.id.strip_prefix(PRESET))
            .map(|id| signal::PresetId::new(id));
        let action = match (act, preset, name) {
            (SAVE_PRESET, _, Some(name)) => {
                let Some(plugin) = self.plugin_at(path) else { return };
                let Some((track, blocks)) = self.track_blocks() else { return };
                let Some((layer, block, _)) = blocks.into_iter().find(|(_, _, processor)| plugin.is(processor)) else {
                    return;
                };
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis());
                signal::PresetAction::SaveBlockPreset {
                    id: signal::PresetId::new(format!("mine.{stamp}")),
                    name,
                    owner: signal::Owner::Track(track.0),
                    layer,
                    block,
                }
            }
            (RENAME_PRESET, Some(id), Some(name)) => signal::PresetAction::RenamePreset { id, name },
            (DELETE_PRESET, Some(id), _) => signal::PresetAction::DeletePreset { id },
            _ => return,
        };
        self.screen.run_action(actions::Action::Presets(action));
    }

    fn names(&self, source: &str, path: &[String]) -> Vec<String> {
        // A plug-in's step is its name wherever the path came from (the
        // inspector's focus goes straight to it).
        (0..path.len())
            .map(|depth| {
                let id = &path[depth];
                if source == PLUGINS
                    && let Some(plugin) = self.plugin_at(std::slice::from_ref(id))
                {
                    return plugin.name;
                }
                self.items(source, &path[..depth])
                    .into_iter()
                    .find(|item| &item.id == id)
                    .map_or_else(|| id.clone(), |item| item.name)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_in_three_formats_is_one_row_added_as_clap_with_its_presets_under_it() {
        let found = [
            ("vst3:ABC".to_owned(), "Pro-Q 4".to_owned(), "FabFilter".to_owned(), false),
            (
                "clap:com.fabfilter.pro-q.4".to_owned(),
                "Pro-Q 4".to_owned(),
                "FabFilter".to_owned(),
                false,
            ),
            ("au:aufx-FQ4p-FabF".to_owned(), "Pro-Q 4".to_owned(), "FabFilter".to_owned(), false),
            ("clap:com.u-he.diva".to_owned(), "Diva".to_owned(), "u-he".to_owned(), true),
        ];
        let plugins = plugins_of(found);
        assert_eq!(plugins.len(), 2, "one row per plug-in, whatever its formats");
        let proq = plugins.iter().find(|plugin| plugin.name == "Pro-Q 4").expect("Pro-Q 4");
        assert_eq!(proq.ids[0], "clap:com.fabfilter.pro-q.4", "added as CLAP first");
        assert_eq!(proq.formats, ["CLAP", "VST3", "AU"]);
        let top = plugin_items(&plugins, &[], &[], &[]);
        assert_eq!(
            top.iter()
                .map(|item| (item.name.as_str(), item.detail.as_str()))
                .collect::<Vec<_>>(),
            [("Effects", "1"), ("Instruments", "1")]
        );
        let effects = plugin_items(&plugins, &[], &["vst3:ABC".to_owned()], &[EFFECTS.to_owned()]);
        assert_eq!(effects.len(), 1);
        assert!(
            effects[0].opens && effects[0].adds && effects[0].live,
            "opens on its presets, has a +, and is on the track (as VST3)"
        );
        assert!(effects[0].tags.contains(&"FabFilter".to_owned()));
        let id = plugin_host::PluginId::parse("vst3:ABC").unwrap();
        let mine = signal::BlockPreset {
            id: signal::PresetId::new("mine.1"),
            name: "Air".into(),
            block: signal::Block::new("1", signal::BlockKind::from_processor(&id, "Pro-Q 4")),
        };
        let presets = plugin_items(&plugins, &[mine], &[], &[EFFECTS.to_owned(), effects[0].id.clone()]);
        assert_eq!(
            presets.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(),
            ["Air"],
            "a preset made as VST3 is Pro-Q 4's whatever format it's added in"
        );
        let straight = plugin_items(&plugins, &[], &[], &[effects[0].id.clone()]);
        assert!(
            straight.is_empty(),
            "straight to a plug-in (the inspector's focus): its presets, none here"
        );
    }

    #[test]
    fn a_folder_lists_its_folders_and_sessions_then_its_audio() {
        // Under the build's own target folder (never the system's temp).
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"), PathBuf::from);
        let dir = target.join(format!("studio-browse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Demos")).unwrap();
        std::fs::create_dir_all(dir.join("Song A")).unwrap();
        std::fs::write(dir.join("Song A").join("Song A.session"), "").unwrap();
        std::fs::write(dir.join("take.wav"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        let items = folder_items(&dir);
        let seen: Vec<(&str, Kind, bool)> = items.iter().map(|item| (item.name.as_str(), item.kind, item.opens)).collect();
        assert_eq!(
            seen,
            [
                ("Demos", Kind::Folder, true),
                ("Song A", Kind::Session, false),
                ("take.wav", Kind::Audio, false)
            ],
            "folders and sessions, then audio; nothing else"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
