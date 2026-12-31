//! What Studio's browser shows (the shared `browser`, Logic's): the
//! selected track's Signal rig, walked module, slot, preset; our own
//! effects and the plug-ins installed, effects and instruments, each opening
//! on its versions, if it comes in several, and its presets; the Songs
//! folder, folder by folder; the sessions opened lately. Loading a
//! rig's preset puts it on the patch playing, as Signal Live does, as one
//! edit; a plug-in's + puts it on the selected track; its preset loads into
//! the track's own of it, or adds it with that preset.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use browser::{Act, Item, Kind, Library, Source};
use dioxus::prelude::*;
use mixer_view_model::placement::{self, Place};
use signal_performance::{Profile, RigFiles, layout};
use track::TrackId;

use crate::{insert_media::preview, screen::Screen};

/// The sources, by id.
pub const RIG: &str = "rig";
pub const PLUGINS: &str = "plugins";
pub const FILES: &str = "files";
pub const SESSIONS: &str = "sessions";
pub const TEMPLATES: &str = "templates";

/// A row pressed in the browser and not let go yet: its source, where it is,
/// itself.
pub(crate) type HeldRow = Rc<RefCell<Option<(String, Vec<String>, Item)>>>;

/// The row held, if there is one, put at `place`, where it was let go.
pub(crate) fn drop_held(screen: &Screen, place: Place) {
    let Some((source, path, item)) = screen.held_row.take() else {
        return;
    };
    StudioLibrary::new(screen.clone()).put_row(&source, &path, &item, Some(place));
}

/// Where the browser goes when it's opened for `place`: the effects, or the
/// instruments when it's one's place.
pub(crate) fn focus_for(project: &project::ProjectState, place: Place) -> browser::Focus {
    let over = match place {
        Place::Over(by) => project.effects.block(by.0),
        _ => None,
    };
    let group = if over.is_some_and(|(_, _, block)| block.kind.is_instrument()) {
        INSTRUMENTS
    } else {
        EFFECTS
    };
    browser::Focus {
        place: browser::Place::at(PLUGINS).inside(group),
        label: String::new(),
    }
}

/// `place` as the browser says it; none once what it was by is gone.
fn said(project: &project::ProjectState, place: Place) -> Option<String> {
    let whose = match place.owner(project)? {
        effect_chains::Owner::Track(track) => {
            let name = project.tracks.get(track)?.name.trim();
            if name.is_empty() {
                "this track".to_owned()
            } else {
                name.to_owned()
            }
        }
        effect_chains::Owner::Master => "the master".to_owned(),
        _ => "this item".to_owned(),
    };
    let by = place
        .by()
        .and_then(|by| project.effects.block(by.0))
        .map(|(_, _, block)| mixer_view_model::inserts::block_name(block))
        .unwrap_or_default();
    Some(match place {
        Place::Before(_) => format!("Before {by} on {whose}"),
        Place::After(_) => format!("After {by} on {whose}"),
        Place::Over(_) => format!("In place of {by} on {whose}"),
        Place::On(_) | Place::NewTrack => format!("Add to {whose}"),
    })
}

/// What a rig's place holds after its module: its module presets
/// (`MODULE_PRESET` + name) and its slots (`SLOT` + name); in a slot, its
/// kind's presets (`BLOCK_PRESET` + name).
const MODULE_PRESET: &str = "module-preset:";
const SLOT: &str = "slot:";
const BLOCK_PRESET: &str = "block-preset:";

/// The plug-ins' place: effects or instruments (`EFFECTS`, `INSTRUMENTS`),
/// then, for one that comes in several versions, `VERSIONS` + the id of the
/// one its + adds, then a plug-in (`PLUGIN` + its id, as `plugin-host` writes
/// it: `clap:org.example.equalizer`), then its presets (`PRESET` + the
/// preset's id).
const EFFECTS: &str = "effects";
const INSTRUMENTS: &str = "instruments";
const VERSIONS: &str = "versions:";
pub const PLUGIN: &str = "plugin:";
const PRESET: &str = "preset:";

/// The plug-ins' acts.
const SAVE_PRESET: &str = "save-preset";
const RENAME_PRESET: &str = "rename-preset";
const DELETE_PRESET: &str = "delete-preset";
const HEAR: &str = "hear";

/// One plug-in, in every format it was found in.
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    pub name: String,
    pub vendor: String,
    pub instrument: bool,
    /// Its ids, the format it's added in first (CLAP, VST3, AU, the rest).
    pub ids: Vec<String>,
    /// The formats, as its row says them when it's pointed at.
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

    /// Whether it's `other` in another version, or the same one.
    fn is_a_version_of(&self, other: &Plugin) -> bool {
        self.instrument == other.instrument
            && self.vendor.eq_ignore_ascii_case(&other.vendor)
            && split_version(&self.name).0.eq_ignore_ascii_case(split_version(&other.name).0)
    }

    /// What a row of it says when it's pointed at: `name`, the maker, the
    /// formats.
    fn tip(&self, name: &str) -> String {
        [name, &self.vendor, &self.formats.join(", ")]
            .into_iter()
            .filter(|each| !each.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// The endings that tell a plug-in's versions apart, beside `x2`, `x4`…, in
/// the order they're listed.
const WAYS: [&str; 4] = ["Stereo", "Mono", "LeftRight", "MidSide"];

/// How many a version is for: 2 of `x2`.
fn count_of(word: &str) -> Option<u32> {
    word.strip_prefix(['x', 'X'])?.parse().ok()
}

/// Which of [`WAYS`] `word` is.
fn way_of(word: &str) -> Option<usize> {
    WAYS.iter().position(|way| way.eq_ignore_ascii_case(word))
}

/// `name` without the ending that says which version it is, and that ending:
/// `A/B Tester`, `x2 Mono`.
fn split_version(name: &str) -> (&str, &str) {
    let mut end = name.len();
    while let Some((before, last)) = name[..end].rsplit_once(' ')
        && (way_of(last).is_some() || count_of(last).is_some())
    {
        end = before.len();
    }
    (&name[..end], name[end..].trim_start())
}

/// Where version `ending` is listed among its plug-in's: its way, then for
/// how many.
fn version_rank(ending: &str) -> (Option<usize>, Option<u32>) {
    (ending.split(' ').find_map(way_of), ending.split(' ').find_map(count_of))
}

/// How well version `ending` fits a track, the least the best: a track is a
/// pair.
fn fit(ending: &str) -> u8 {
    match version_rank(ending) {
        (Some(0), _) => 0,
        (None, None) => 1,
        (None, Some(2)) => 2,
        _ => 3,
    }
}

/// The order formats are added in.
fn format_rank(format: &str) -> usize {
    ["clap", "vst3", "au"]
        .iter()
        .position(|each| format.eq_ignore_ascii_case(each))
        .unwrap_or(3)
}

/// Maker `vendor` without the `format` some end it with: `LSP CLAP` and
/// `LSP VST3` are one.
fn maker<'a>(vendor: &'a str, format: &str) -> &'a str {
    match vendor.rsplit_once(' ') {
        Some((maker, last)) if last.eq_ignore_ascii_case(format) => maker,
        _ => vendor,
    }
}

/// Our own effects, as a strip's + lists them. The kit is played by notes.
fn built_in() -> impl Iterator<Item = Plugin> {
    use mixer_view_model::inserts::{NOTE_EFFECTS, OFFERED};
    OFFERED.into_iter().chain(NOTE_EFFECTS).map(|(id, name)| Plugin {
        name: name.to_owned(),
        vendor: "FastTrackStudio".to_owned(),
        instrument: id == "fts:layers",
        ids: vec![id.to_owned()],
        formats: vec!["Built in".to_owned()],
    })
}

/// `found` (each plug-in once per format: `(id, name, vendor, instrument)`)
/// as plug-ins, each once whatever its formats, by name, its versions side by
/// side.
#[must_use]
pub fn plugins_of(found: impl IntoIterator<Item = (String, String, String, bool)>) -> Vec<Plugin> {
    let mut out: Vec<Plugin> = Vec::new();
    for (id, name, vendor, instrument) in found {
        let format = id.split(':').next().unwrap_or_default().to_owned();
        let vendor = maker(&vendor, &format).to_owned();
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
    out.sort_by_cached_key(|plugin| {
        let (name, ending) = split_version(&plugin.name);
        (name.to_lowercase(), version_rank(ending))
    });
    out
}

/// The effects among `plugins`, or the instruments, in their order: each with
/// its versions, itself alone when it has none.
fn listed(plugins: &[Plugin], instrument: bool) -> Vec<Vec<&Plugin>> {
    let mut out: Vec<Vec<&Plugin>> = Vec::new();
    for plugin in plugins.iter().filter(|plugin| plugin.instrument == instrument) {
        match out.iter_mut().find(|versions| plugin.is_a_version_of(versions[0])) {
            Some(versions) => versions.push(plugin),
            None => out.push(vec![plugin]),
        }
    }
    out
}

/// The plug-ins' tree at `path`: effects and instruments; the plug-ins of
/// one; the versions of a plug-in that comes in several; a plug-in's presets
/// (`presets`, every block preset). `live` is what's on the selected track
/// (processor ids).
fn plugin_items(plugins: &[Plugin], presets: &[signal::BlockPreset], live: &[String], path: &[String]) -> Vec<Item> {
    let step = path.last().map_or("", String::as_str);
    let find = |id: &str| plugins.iter().find(|plugin| plugin.is(id));
    if let Some(plugin) = step.strip_prefix(PLUGIN).and_then(find) {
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
    let saved: Vec<String> = presets.iter().map(|preset| preset.block.kind.processor().to_string()).collect();
    let is_live = |plugin: &Plugin| live.iter().any(|id| plugin.is(id));
    // It opens where it holds something, or can be given something: what's on
    // the track can be saved.
    let item = |plugin: &Plugin| Item {
        id: plugin.id(),
        name: plugin.name.clone(),
        kind: Kind::Plugin,
        tip: plugin.tip(&plugin.name),
        tags: Some(plugin.vendor.clone()).filter(|maker| !maker.is_empty()).into_iter().collect(),
        opens: is_live(plugin) || saved.iter().any(|id| plugin.is(id)),
        adds: true,
        live: is_live(plugin),
        ..Item::default()
    };
    if let Some(of) = step.strip_prefix(VERSIONS).and_then(find) {
        return plugins
            .iter()
            .filter(|plugin| plugin.is_a_version_of(of))
            .map(|plugin| {
                let (name, ending) = split_version(&plugin.name);
                Item {
                    name: if ending.is_empty() { name } else { ending }.to_owned(),
                    detail: name.to_owned(),
                    ..item(plugin)
                }
            })
            .collect();
    }
    let row = |versions: Vec<&Plugin>| {
        let fits = |plugin: &&Plugin| fit(split_version(&plugin.name).1);
        let best = versions.iter().copied().min_by_key(fits).expect("a plug-in, at the least");
        if versions.len() == 1 {
            return item(best);
        }
        let name = split_version(&best.name).0;
        Item {
            id: format!("{VERSIONS}{}", best.ids.first().cloned().unwrap_or_default()),
            name: name.to_owned(),
            tip: best.tip(name),
            opens: true,
            live: versions.iter().copied().any(is_live),
            ..item(best)
        }
    };
    match path {
        [] => [(EFFECTS, "Effects", false), (INSTRUMENTS, "Instruments", true)]
            .into_iter()
            .map(|(id, name, instrument)| Item {
                id: id.to_owned(),
                name: name.to_owned(),
                kind: Kind::Folder,
                detail: listed(plugins, instrument).len().to_string(),
                opens: true,
                ..Item::default()
            })
            .collect(),
        [group] => listed(plugins, group == INSTRUMENTS).into_iter().map(row).collect(),
        _ => Vec::new(),
    }
}

/// The track templates: each of the golden template's groups, the tracks it
/// adds said on its row.
fn template_items() -> Vec<Item> {
    timeline_view_model::templates::OFFERED
        .into_iter()
        .filter_map(|name| {
            let template = timeline_view_model::templates::group(name)?;
            Some(Item {
                id: name.to_owned(),
                name: name.to_owned(),
                kind: Kind::Template,
                detail: format!("{} tracks", template.tracks.len()),
                tags: vec!["Template".to_owned()],
                ..Item::default()
            })
        })
        .collect()
}

/// The audio files the Files source lists.
const AUDIO: &[&str] = &[
    "wav", "wave", "bwf", "aif", "aiff", "flac", "mp3", "ogg", "oga", "m4a", "mid", "midi", "rf64", "w64",
];

/// Whether `path` is a kind of file the song can play.
#[cfg(any(feature = "window", test))]
pub(crate) fn plays(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|kind| kind.to_str())
        .is_some_and(|kind| AUDIO.iter().any(|known| known.eq_ignore_ascii_case(kind)))
}

/// Studio's library, read from the window's screen as it is when asked.
pub struct StudioLibrary {
    screen: Screen,
    /// Under a finger: a sheet over the page, away once something's added.
    touch: bool,
    /// The plug-ins, once they're read for what's drawn now.
    plugins: RefCell<Option<Rc<Vec<Plugin>>>>,
}

type TrackBlock = (String, String, String);

impl StudioLibrary {
    #[must_use]
    pub fn new(screen: Screen) -> StudioLibrary {
        StudioLibrary::of(screen, false)
    }

    pub(crate) fn of(screen: Screen, touch: bool) -> StudioLibrary {
        StudioLibrary {
            screen,
            touch,
            plugins: RefCell::default(),
        }
    }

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

    /// Our own effects, then the plug-ins the engine's host found.
    fn plugins(&self) -> Rc<Vec<Plugin>> {
        if let Some(read) = &*self.plugins.borrow() {
            return Rc::clone(read);
        }
        let hub = self.screen.platform.hub.as_ref();
        let found = hub.map(|hub| hub.borrow().engine().installed_plugins()).unwrap_or_default();
        let found = found
            .into_iter()
            .map(|plugin| (plugin.id.to_string(), plugin.name, plugin.vendor, plugin.instrument));
        let read = Rc::new(built_in().chain(plugins_of(found)).collect::<Vec<_>>());
        *self.plugins.borrow_mut() = Some(Rc::clone(&read));
        read
    }

    /// The selected track, and each block on it: its layer, its id, its
    /// processor.
    fn track_blocks(&self) -> Option<(TrackId, Vec<TrackBlock>)> {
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
        self.plugin(path.iter().rev().find_map(|step| step.strip_prefix(PLUGIN))?)
    }

    /// The plug-in that is `id`.
    fn plugin(&self, id: &str) -> Option<Plugin> {
        self.plugins().iter().find(|plugin| plugin.is(id)).cloned()
    }

    /// The block preset `id`.
    fn block_preset(&self, id: &str) -> Option<signal::BlockPreset> {
        self.screen.presets.peek().blocks.iter().find(|preset| preset.id.0 == id).cloned()
    }

    /// Whether notes play it: our own instruments, our kit, a plug-in that
    /// says so.
    fn plays_notes(&self, kind: &signal::BlockKind) -> bool {
        let id = kind.processor().to_string();
        kind.is_instrument() || self.plugins().iter().any(|plugin| plugin.instrument && plugin.is(&id))
    }

    /// The slot or the gap it was opened for, while it's there.
    fn aimed(&self) -> Option<Place> {
        let place = (*self.screen.browse_into.peek())?;
        place.owner(&self.screen.project.peek()).map(|_| place)
    }

    /// Where a press puts a row: where it was opened for; else on the
    /// selected track; with none, an instrument makes its own.
    fn pressed_place(&self, kind: &signal::BlockKind) -> Option<Place> {
        if let Some(place) = self.aimed() {
            return Some(place);
        }
        match self.selected() {
            Some(track) => Some(Place::On(effect_chains::Owner::Track(track))),
            None if self.plays_notes(kind) => Some(Place::NewTrack),
            None => {
                self.refuse("Select a track to add it to");
                None
            }
        }
    }

    /// `block` heard where it was opened for, as it would be there.
    fn heard_there(&self, block: signal::Block) -> Option<preview::Try> {
        let (place, project) = (self.aimed()?, self.screen.project.peek());
        let effect_chains::Owner::Track(track) = place.owner(&project)? else {
            return None;
        };
        let placed = placement::place(&project, block, "", place, &|kind| self.plays_notes(kind)).ok()?;
        match placed.edit {
            mixer_view_model::Edit::Together(actions) => Some(preview::Try::On(track, actions)),
            _ => None,
        }
    }

    /// The block a plug-in's row adds.
    fn block_of(&self, item: &Item) -> Option<(signal::Block, Plugin)> {
        let plugin = self.plugin_of(item)?;
        let id = plugin.ids.first().and_then(|id| plugin_id(id))?;
        let kind = signal::BlockKind::from_processor(&id, plugin.name.clone());
        Some((signal::Block::new("", kind), plugin))
    }

    /// Something was added at `place`: the next goes after it, and a sheet
    /// has done what it came up for.
    fn added(&self, place: Place, block: effect_chains::BlockId) {
        let mut into = self.screen.browse_into;
        if *into.peek() != Some(place) {
            return;
        }
        match place {
            Place::Over(_) => {}
            _ if self.touch => into.set(None),
            Place::After(_) => into.set(Some(Place::After(block))),
            _ => {}
        }
    }

    fn refuse(&self, why: impl Into<String>) {
        let mut refused = self.screen.refused;
        refused.set(Some(why.into()));
    }

    /// `block`, called `name`, put at `place` as one step, its window opened
    /// with it.
    fn put(&self, block: signal::Block, name: &str, place: Place) {
        let project = self.screen.project.peek().clone();
        match placement::place(&project, block, name, place, &|kind| self.plays_notes(kind)) {
            Ok(placed) => {
                self.screen.run(placed.edit.into());
                if let Some(track) = placed.track {
                    self.screen.pick_track(track);
                }
                self.added(place, placed.block);
                // The page under a finger shows the effect itself.
                if !self.touch {
                    self.open_added(placed.block);
                }
            }
            Err(why) => self.refuse(why),
        }
    }

    /// `preset` put at `place`: into the effect there when it's one of the
    /// same, or into a track's own of it; else added with it.
    fn put_preset(&self, preset: signal::BlockPreset, place: Place) {
        let processor = preset.block.kind.processor();
        let project = self.screen.project.peek().clone();
        let own = match place {
            Place::Over(over) => project
                .effects
                .block(over.0)
                .filter(|(_, _, there)| there.kind.processor() == processor)
                .map(|(owner, layer, there)| (owner, layer.to_owned(), there.id.clone())),
            Place::On(owner) => project.effects.chain(owner).and_then(|chain| {
                chain.lanes.iter().find_map(|lane| {
                    let there = lane.blocks.iter().find(|there| there.kind.processor() == processor)?;
                    Some((owner, lane.name.clone(), there.id.clone()))
                })
            }),
            Place::Before(_) | Place::After(_) | Place::NewTrack => None,
        };
        let own = own.and_then(|(owner, layer, block)| match owner {
            effect_chains::Owner::Track(track) => Some((track, layer, block)),
            _ => None,
        });
        match own {
            Some((track, layer, block)) => self
                .screen
                .run_action(actions::Action::Presets(signal::PresetAction::LoadBlockPreset {
                    id: preset.id,
                    owner: signal::Owner::Track(track.0),
                    layer,
                    block,
                })),
            None => self.put(preset.block, &preset.name, place),
        }
    }

    /// The template `name`'s tracks, added under what's there.
    fn put_template(&self, name: &str) {
        let Some(template) = timeline_view_model::templates::group(name) else {
            return;
        };
        // Let go of before the edit runs, which writes it.
        let project = self.screen.project.peek().clone();
        match timeline_view_model::templates::insert(&project, &template) {
            Ok(edit) => self.screen.run(edit),
            Err(why) => self.refuse(why),
        }
    }

    /// `item` of `path` put at `place`.
    fn put_row(&self, source: &str, path: &[String], item: &Item, place: Option<Place>) {
        let place_for = |kind: &signal::BlockKind| place.or_else(|| self.pressed_place(kind));
        match (source, item.kind) {
            (PLUGINS, Kind::Plugin) => {
                let Some((block, plugin)) = self.block_of(item) else { return };
                if let Some(place) = place_for(&block.kind) {
                    self.put(block, &plugin.name, place);
                }
            }
            (PLUGINS, Kind::Preset) => {
                let Some(preset) = item.id.strip_prefix(PRESET).and_then(|id| self.block_preset(id)) else {
                    return;
                };
                if let Some(place) = place_for(&preset.block.kind) {
                    self.put_preset(preset, place);
                }
            }
            (TEMPLATES, Kind::Template) => self.put_template(&item.id),
            // A rig's preset goes to the rig, wherever it's let go.
            _ => self.load(source, path, item),
        }
    }

    /// The window of `block`, just added: a plug-in's is its own, there once
    /// the engine has it running.
    fn open_added(&self, block: effect_chains::BlockId) {
        let project = self.screen.project.peek();
        let added = project.effects.block(block.0).map(|(_, _, added)| added.kind.clone());
        drop(project);
        match added {
            // Refused, which is said already.
            None => return,
            Some(signal::BlockKind::Signal(_)) => return self.screen.open_listed_effect(block),
            Some(signal::BlockKind::Plugin(_)) => {}
        }
        let Some(hub) = self.screen.platform.hub.clone() else { return };
        let screen = self.screen.clone();
        let song = screen.studio().borrow().song();
        dioxus::core::spawn_forever(async move {
            // Ten seconds: any later it would come up over something else.
            for _ in 0..600 {
                futures_timer::Delay::new(std::time::Duration::from_millis(16)).await;
                let gone = screen.project.peek().effects.block(block.0).is_none();
                if gone || screen.studio().borrow().song() != song {
                    return;
                }
                let running = matches!(hub.borrow().engine().effect_feeds(block.0), Ok(Some(_)));
                if running {
                    let open = plugin_host::PluginQuery::OpenEditor { slot: block.0 };
                    return screen.run_action(actions::Action::PluginQuery(open));
                }
            }
        });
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

    /// `profile`'s playing patch, changed by `change`, as one edit of
    /// `track`'s rig.
    pub(crate) fn playing_edit(
        &self,
        track: TrackId,
        mut profile: Profile,
        change: impl FnOnce(&mut signal::Chain) -> Result<(), String>,
    ) -> Option<effect_chains::EffectsAction> {
        let playing = profile.playing.clone();
        let Some(patch) = profile
            .stacks
            .iter_mut()
            .find(|stack| stack.id == playing.stack)
            .and_then(|stack| stack.patches.iter_mut().find(|patch| patch.id == playing.patch))
        else {
            tracing::warn!("browser: the rig has no patch playing");
            return None;
        };
        if let Err(why) = change(&mut patch.chain) {
            tracing::warn!(%why, "browser: the preset didn't load");
            return None;
        }
        // The project let go of before the edit runs, which writes it.
        let edit = studio_engine::rig::profile_edit(&self.screen.project.peek(), track, &profile);
        if edit.is_none() {
            tracing::warn!("browser: the track holds no rig");
        }
        edit
    }

    /// What loading `item`, a preset of the rig's at `path`, does to the
    /// patch playing.
    fn rig_edit(&self, path: &[String], item: &Item) -> Option<(TrackId, effect_chains::EffectsAction)> {
        let (track, profile) = self.rig()?;
        let files = Self::files(&profile);
        let edit = if let Some(name) = item.id.strip_prefix(MODULE_PRESET) {
            let preset = files.load_module_preset(path.first()?, name);
            let preset = preset
                .inspect_err(|why| tracing::warn!(?why, "browser: the module preset didn't read"))
                .ok()?;
            self.playing_edit(track, profile, |chain| {
                signal_live_view::library::apply_module(chain, &preset);
                Ok(())
            })
        } else {
            let (name, kind) = (item.id.strip_prefix(BLOCK_PRESET)?, item.detail.clone());
            let preset = files.load_preset(&kind, name);
            let preset = preset
                .inspect_err(|why| tracing::warn!(?why, "browser: the block preset didn't read"))
                .ok()?;
            self.playing_edit(track, profile, |chain| {
                signal_live_view::library::apply_block(chain, &kind, &preset, None).map(|_| ())
            })
        };
        Some((track, edit?))
    }

    /// The plug-in a row stands for, by the id its + adds.
    fn plugin_of(&self, item: &Item) -> Option<Plugin> {
        self.plugin(item.id.strip_prefix(PLUGIN).or_else(|| item.id.strip_prefix(VERSIONS))?)
    }

    fn selected(&self) -> Option<TrackId> {
        self.screen.timeline.peek().presence.tracks.first().copied()
    }

    fn hear_plugin(&self, item: &Item) {
        let Some((block, plugin)) = self.block_of(item) else { return };
        if let Some(there) = self.heard_there(block) {
            return preview::hear(&self.screen, there);
        }
        let Some(id) = plugin.ids.into_iter().next() else { return };
        let track = self.selected();
        preview::hear(&self.screen, preview::Try::Source(render::AuditionSource::Plugin { id, track }));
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

/// `id` (`clap:org.example.equalizer`) as the processor a block names.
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
        // Asked first each time the browser is drawn: the plug-ins are read
        // again once for it, not for every place a search looks in.
        *self.plugins.borrow_mut() = None;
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
            id: TEMPLATES.to_owned(),
            name: "Templates".to_owned(),
            kind: Kind::Template,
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
            TEMPLATES if path.is_empty() => template_items(),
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

    fn target(&self) -> Option<String> {
        said(&self.screen.project.peek(), self.aimed()?)
    }

    fn leave_target(&self) {
        let mut into = self.screen.browse_into;
        if into.peek().is_some() {
            into.set(None);
        }
    }

    fn adds_to(&self) -> Option<String> {
        if let Some(place) = self.aimed() {
            return said(&self.screen.project.peek(), Place::On(place.owner(&self.screen.project.peek())?))
                .map(|said| said.trim_start_matches("Add to ").to_owned());
        }
        let track = self.screen.timeline.peek().presence.tracks.first().copied()?;
        let project = self.screen.project.peek();
        let name = project.tracks.get(track)?.name.trim();
        Some(if name.is_empty() { "the selected track" } else { name }.to_owned())
    }

    fn audition(&self, source: &str, path: &[String], item: &Item) {
        let heard = match (source, item.kind) {
            (FILES, Kind::Audio) => self
                .media_paths(source, &[(path.to_vec(), item.clone())])
                .first()
                .map(|file| preview::Try::file(file)),
            (PLUGINS, Kind::Preset) => item.id.strip_prefix(PRESET).and_then(|id| {
                let there = self.block_preset(id).and_then(|preset| self.heard_there(preset.block));
                there.or_else(|| {
                    Some(preview::Try::Source(render::AuditionSource::Preset {
                        id: id.to_owned(),
                        track: self.selected(),
                    }))
                })
            }),
            // One of ours is there at once, so it's heard in the slot's place
            // as it's picked; a plug-in takes a while ([`HEAR`]).
            (PLUGINS, Kind::Plugin) => self
                .block_of(item)
                .filter(|(block, _)| matches!(block.kind, signal::BlockKind::Signal(_)))
                .and_then(|(block, _)| self.heard_there(block)),
            (RIG, Kind::Preset) => self
                .rig_edit(path, item)
                .map(|(track, edit)| preview::Try::On(track, vec![edit.into()])),
            _ => None,
        };
        match heard {
            Some(heard) => preview::hear(&self.screen, heard),
            None => self.stop_audition(),
        }
    }
    fn stop_audition(&self) {
        preview::stop(&self.screen);
    }
    fn press_files(&self, source: &str, files: &[(Vec<String>, Item)]) {
        *self.screen.held_files.borrow_mut() = self.media_paths(source, files);
    }
    fn press_row(&self, source: &str, path: &[String], item: &Item) {
        *self.screen.held_row.borrow_mut() = Some((source.to_owned(), path.to_vec(), item.clone()));
    }
    fn let_go_row(&self) {
        self.screen.held_row.take();
    }
    fn load_files(&self, source: &str, files: &[(Vec<String>, Item)], separate: bool) {
        let paths = self.media_paths(source, files);
        if !paths.is_empty() {
            crate::insert_media::at_cursor(&self.screen, paths, separate, false)
        }
    }
    fn load(&self, source: &str, path: &[String], item: &Item) {
        self.stop_audition();
        match (source, item.kind) {
            (RIG, Kind::Preset) => {
                if let Some((_, edit)) = self.rig_edit(path, item) {
                    self.screen.run_action(actions::Action::Effects(edit));
                }
            }
            (PLUGINS, _) | (TEMPLATES, _) => self.put_row(source, path, item, None),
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
            // Not with the press, as a preset is: a plug-in takes a while to
            // open, and picking one isn't always to hear it.
            Some(item) if item.kind == Kind::Plugin => vec![Act {
                id: HEAR.to_owned(),
                label: "Hear".to_owned(),
                asks: None,
            }],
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
        if let (HEAR, Some(item)) = (act, picked) {
            return self.hear_plugin(item);
        }
        let preset = picked.and_then(|item| item.id.strip_prefix(PRESET)).map(signal::PresetId::new);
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
        (0..path.len())
            .map(|depth| {
                let id = &path[depth];
                let listed = self.items(source, &path[..depth]).into_iter().find(|item| &item.id == id);
                // The inspector's focus goes straight to a plug-in, which is
                // its name there too.
                let straight = || self.plugin_at(std::slice::from_ref(id)).filter(|_| source == PLUGINS);
                listed
                    .map(|item| item.name)
                    .or_else(|| straight().map(|plugin| plugin.name))
                    .unwrap_or_else(|| id.clone())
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
                "clap:org.example.equalizer".to_owned(),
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
        assert_eq!(proq.ids[0], "clap:org.example.equalizer", "added as CLAP first");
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

    /// One maker's compressor and tester, each version a plug-in of its own
    /// in two formats, and a plug-in that comes in one version.
    fn in_versions() -> Vec<Plugin> {
        let names = [
            "Compressor Mono",
            "Compressor MidSide",
            "Compressor Stereo",
            "A/B Tester x8 Stereo",
            "A/B Tester x2 Mono",
            "A/B Tester x2 Stereo",
            "Spectrum x1",
            "Spectrum x2",
            "Spectrum x12",
            "Oscillator Mono",
        ];
        let found = names.into_iter().flat_map(|name| {
            ["clap", "vst3"].map(|format| {
                let id = format!("{format}:{}", name.to_lowercase().replace(' ', "-"));
                (id, name.to_owned(), format!("Maker {}", format.to_uppercase()), false)
            })
        });
        plugins_of(found)
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn a_plugin_in_several_versions_is_one_row_that_opens_on_them() {
        let plugins = in_versions();
        let effects = [EFFECTS.to_owned()];
        let rows = plugin_items(&plugins, &[], &[], &effects);
        assert_eq!(names(&rows), ["A/B Tester", "Compressor", "Oscillator Mono", "Spectrum"]);
        let added: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(
            added,
            [
                "versions:clap:a/b-tester-x2-stereo",
                "versions:clap:compressor-stereo",
                "plugin:clap:oscillator-mono",
                "versions:clap:spectrum-x2",
            ],
            "+ adds the one for a pair, the smallest of them"
        );
        assert_eq!(rows[0].tags, ["Maker"], "one maker, and no format among the chips");
        assert_eq!(rows[0].said(), "A/B Tester · Maker · CLAP, VST3");
        assert_eq!(rows[0].detail, "", "the row's room is the name's");
        let opens: Vec<bool> = rows.iter().map(|row| row.opens).collect();
        assert_eq!(opens, [true, true, false, true], "one version with no preset holds nothing");

        let inside = plugin_items(
            &plugins,
            &[],
            &["vst3:a/b-tester-x2-mono".to_owned()],
            &[EFFECTS.to_owned(), rows[0].id.clone()],
        );
        assert_eq!(names(&inside), ["x2 Stereo", "x8 Stereo", "x2 Mono"]);
        assert_eq!(inside[2].id, "plugin:clap:a/b-tester-x2-mono");
        assert_eq!(inside[2].said(), "A/B Tester x2 Mono · Maker · CLAP, VST3");
        let on: Vec<(bool, bool)> = inside.iter().map(|row| (row.live, row.opens)).collect();
        assert_eq!(on, [(false, false), (false, false), (true, true)], "the one on the track");
    }

    #[test]
    fn only_a_versions_ending_is_taken_off_a_name() {
        assert_eq!(
            split_version("Graphic Equalizer x16 LeftRight"),
            ("Graphic Equalizer", "x16 LeftRight")
        );
        assert_eq!(split_version("Crossover Stereo x8"), ("Crossover", "Stereo x8"));
        assert_eq!(split_version("Pro-Q 4"), ("Pro-Q 4", ""));
        assert_eq!(split_version("CompX2"), ("CompX2", ""));
        assert_eq!(split_version("Mono"), ("Mono", ""));
    }

    /// The plug-ins as a library: what a search in them finds.
    struct Plugins(Vec<Plugin>);

    impl Library for Plugins {
        fn sources(&self) -> Vec<Source> {
            Vec::new()
        }

        fn items(&self, _: &str, path: &[String]) -> Vec<Item> {
            plugin_items(&self.0, &[], &[], path)
        }

        fn load(&self, _: &str, _: &[String], _: &Item) {}
    }

    #[test]
    fn a_search_finds_our_own_effect_first_and_a_plugin_once() {
        let library = Plugins(built_in().chain(in_versions()).collect());
        let effects = plugin_items(&library.0, &[], &[], &[EFFECTS.to_owned()]);
        let offered = mixer_view_model::inserts::OFFERED.map(|(_, name)| name);
        assert_eq!(
            names(&effects)[..offered.len() - 1],
            offered[..offered.len() - 1],
            "ours, as a strip's + has them"
        );
        let kit = plugin_items(&library.0, &[], &[], &[INSTRUMENTS.to_owned()]);
        assert_eq!(names(&kit), ["Drum kit"]);
        let search = |text: &str| {
            let query = browser::Query {
                text: text.to_owned(),
                tags: Vec::new(),
            };
            let found = browser::found(&library, &browser::Place::at(PLUGINS), &query, 100);
            found.into_iter().map(|(_, item)| (item.id, item.name)).collect::<Vec<_>>()
        };
        let row = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        assert_eq!(
            search("compressor"),
            [
                row("plugin:fts:comp", "Compressor"),
                row("versions:clap:compressor-stereo", "Compressor")
            ]
        );
        assert_eq!(search("compressor midside"), [row("plugin:clap:compressor-midside", "MidSide")]);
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
