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

pub(crate) mod folders;
mod recent;

use folders::What;

/// The sources, by id.
pub const RIG: &str = "rig";
pub const PLUGINS: &str = "plugins";
pub const FILES: &str = "files";
pub const SESSIONS: &str = "sessions";
pub const LIGHTING: &str = "lighting";
pub const TEMPLATES: &str = "templates";
pub const PRESETS: &str = "presets";
pub const SNAPSHOTS: &str = "snapshots";
pub const SETLISTS: &str = "setlists";
pub const SAMPLES: &str = "samples";
pub const MIDI: &str = "midi";
pub const LOCATIONS: &str = "locations";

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
        place: browser::Place::at(group),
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

/// What the presets' place holds: each level's (`signal`'s own words).
const BLOCKS: &str = "blocks";
const MODULES: &str = "modules";
const LAYERS: &str = "layers";
const CHAINS: &str = "chains";
/// …and the rigs' profiles, `PROFILE` + name.
const PROFILES: &str = "profiles";
const PROFILE: &str = "profile:";

/// What the samples' place holds.
const LOOPS: &str = "loops";
const ONE_SHOTS: &str = "one-shots";

/// A maker's plug-ins, `MAKER` + its name.
const MAKER: &str = "maker:";

const ADD_FOLDER: &str = "add-folder";
const FORGET_FOLDER: &str = "forget-folder";
const KEEP_MIX: &str = "keep-mix";
const COMPARE_MIX: &str = "compare-mix";

/// `source` and `path` as the library keeps them: Effects and Instruments are
/// folders of the plug-ins' source with a way in of their own.
fn whole<'a>(source: &'a str, path: &[String]) -> (&'a str, Vec<String>) {
    match source {
        EFFECTS | INSTRUMENTS => (PLUGINS, std::iter::once(source.to_owned()).chain(path.iter().cloned()).collect()),
        _ => (source, path.to_vec()),
    }
}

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
    let item = |plugin: &Plugin| {
        let symbol = plugin.ids.first().and_then(|id| session_touch::symbol::of(id));
        Item {
            id: plugin.id(),
            name: plugin.name.clone(),
            kind: Kind::Plugin,
            tip: plugin.tip(&plugin.name),
            tags: Some(plugin.vendor.clone()).filter(|maker| !maker.is_empty()).into_iter().collect(),
            opens: is_live(plugin) || saved.iter().any(|id| plugin.is(id)),
            adds: true,
            live: is_live(plugin),
            colour: symbol.and_then(|symbol| symbol.colour).map(str::to_owned),
            symbol: symbol.map(|symbol| symbol.path),
            ..Item::default()
        }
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
        [] => {
            let mut makers: Vec<(&str, usize)> = Vec::new();
            for plugin in plugins.iter().filter(|plugin| !plugin.vendor.is_empty()) {
                match makers.iter_mut().find(|(maker, _)| maker.eq_ignore_ascii_case(&plugin.vendor)) {
                    Some((_, count)) => *count += 1,
                    None => makers.push((&plugin.vendor, 1)),
                }
            }
            makers.sort_by_cached_key(|(maker, _)| maker.to_lowercase());
            let makers = makers.into_iter().map(|(maker, count)| Item {
                id: format!("{MAKER}{maker}"),
                name: maker.to_owned(),
                kind: Kind::Folder,
                detail: count.to_string(),
                opens: true,
                ..Item::default()
            });
            [(EFFECTS, "Effects", false), (INSTRUMENTS, "Instruments", true)]
                .into_iter()
                .map(|(id, name, instrument)| Item {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    kind: Kind::Folder,
                    detail: listed(plugins, instrument).len().to_string(),
                    opens: true,
                    ..Item::default()
                })
                .chain(makers)
                .collect()
        }
        [group] if group.starts_with(MAKER) => {
            let maker = group.trim_start_matches(MAKER);
            let theirs: Vec<Plugin> = plugins
                .iter()
                .filter(|plugin| plugin.vendor.eq_ignore_ascii_case(maker))
                .cloned()
                .collect();
            let rows = [false, true].into_iter().flat_map(|instrument| listed(&theirs, instrument));
            rows.map(row).collect()
        }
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

/// The lighting effects the source lists: their kinds (chase, hit, move;
/// each effect's first word), then a kind's effects.
fn effect_items(effects: &[(String, Vec<String>)], path: &[String]) -> Vec<Item> {
    let kind_of = |tags: &[String]| tags.first().cloned().unwrap_or_else(|| "other".to_owned());
    match path {
        [] => {
            let kinds: std::collections::BTreeSet<String> = effects.iter().map(|(_, tags)| kind_of(tags)).collect();
            let folder = |kind: String| Item {
                id: kind.clone(),
                name: capital(&kind),
                kind: Kind::Folder,
                opens: true,
                ..Item::default()
            };
            kinds.into_iter().map(folder).collect()
        }
        [kind] => effects
            .iter()
            .filter(|(_, tags)| kind_of(tags) == *kind)
            .map(|(name, tags)| Item {
                id: name.clone(),
                name: name.clone(),
                kind: Kind::Preset,
                detail: tags.iter().skip(1).cloned().collect::<Vec<_>>().join(", "),
                tags: tags.clone(),
                ..Item::default()
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `word` with a capital.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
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
        || path.to_str().is_some_and(image_item::is_image)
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
        let (source, path) = whole(source, path);
        let path = path.as_slice();
        let place_for = |kind: &signal::BlockKind| place.or_else(|| self.pressed_place(kind));
        match (source, item.kind) {
            (PLUGINS, Kind::Plugin) => {
                let Some((block, plugin)) = self.block_of(item) else { return };
                if let Some(place) = place_for(&block.kind) {
                    self.put(block, &plugin.name, place);
                    if let (Some(file), Some(id)) = (self.recent_file(), plugin.ids.first()) {
                        recent::used(&file, id);
                    }
                }
            }
            (PLUGINS | PRESETS, Kind::Preset) => {
                let Some(preset) = item.id.strip_prefix(PRESET).and_then(|id| self.block_preset(id)) else {
                    return self.load_level(item, place);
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

    /// Lighting effect `name` as a layer of the lighting item selected.
    fn add_effect(&self, name: &str) {
        let project = self.screen.project.peek().clone();
        let picked = self.screen.timeline.peek().presence.items.clone();
        let item = picked
            .iter()
            .filter_map(|id| project.items.get(*id))
            .find(|item| item.kind == lighting_item::KIND);
        let mut refused = self.screen.refused;
        let Some(item) = item else {
            return refused.set(Some("Select a lighting item to add it to".into()));
        };
        match timeline_view_model::dropping::layered(&project, item, name, 0.0) {
            Ok(edit) => self.screen.run(timeline_view_model::Edit::Together(vec![edit])),
            Err(why) => refused.set(Some(why.to_string())),
        }
    }

    /// Resolve browser rows against the Songs folder.
    fn media_paths(&self, source: &str, files: &[(Vec<String>, Item)]) -> Vec<PathBuf> {
        let root = match source {
            FILES => self.songs().unwrap_or_default(),
            // Their rows, or their first step in, are whole paths.
            SAMPLES | MIDI | LOCATIONS => PathBuf::new(),
            _ => return Vec::new(),
        };
        if matches!(source, SAMPLES | MIDI) {
            return files.iter().map(|(_, item)| PathBuf::from(&item.id)).collect();
        }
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

    /// The whole chain a preset of more than a block, or a profile, goes on:
    /// where it was let go, where the browser was opened for, or the
    /// selected track's.
    fn whose(&self, place: Option<Place>) -> Option<effect_chains::Owner> {
        let project = self.screen.project.peek();
        place
            .or_else(|| self.aimed())
            .and_then(|place| place.owner(&project))
            .or_else(|| self.selected().map(effect_chains::Owner::Track))
    }

    /// What loading `item`, a preset of a module, a layer or a chain, does to
    /// `owner`'s chain.
    fn level_action(&self, item: &Item, owner: effect_chains::Owner) -> Option<signal::PresetAction> {
        let id = signal::PresetId::new(item.id.strip_prefix(PRESET)?);
        let project = self.screen.project.peek();
        let chain = project.effects.chain(owner);
        let layer = chain
            .and_then(|chain| chain.lanes.first())
            .map_or("Main", |layer| &layer.name)
            .to_owned();
        let owner = mixer_view_model::inserts::preset_owner(owner);
        Some(match self.screen.presets.peek().level(&id)? {
            signal::Level::Block => return None,
            signal::Level::Module => {
                let taken = |name: &String| chain.is_some_and(|chain| chain.lanes.iter().any(|layer| layer.module(name).is_some()));
                let module = (1..).map(|n| format!("m{n}")).find(|name| !taken(name))?;
                signal::PresetAction::LoadModulePreset {
                    id,
                    owner,
                    layer,
                    module,
                    at: None,
                }
            }
            signal::Level::Layer => signal::PresetAction::LoadLayerPreset { id, owner, layer },
            signal::Level::Chain => signal::PresetAction::LoadChainPreset { id, owner },
        })
    }

    fn load_level(&self, item: &Item, place: Option<Place>) {
        let Some(owner) = self.whose(place) else {
            return self.refuse("Select a track to load it on");
        };
        if let Some(name) = item.id.strip_prefix(PROFILE) {
            return match self.profile_edit(name, owner) {
                Some(edit) => self.screen.run_action(actions::Action::Effects(edit)),
                None => self.refuse("A profile goes on a track with a rig"),
            };
        }
        if let Some(action) = self.level_action(item, owner) {
            self.screen.run_action(actions::Action::Presets(action));
        }
    }

    /// Profile `name` in place of the one on `owner`'s rig.
    fn profile_edit(&self, name: &str, owner: effect_chains::Owner) -> Option<effect_chains::EffectsAction> {
        let effect_chains::Owner::Track(track) = owner else { return None };
        studio_engine::rig::profile_on(&self.screen.project.peek(), track)?;
        let (_, profile) = studio_assembly::rig::open_profile(&studio_assembly::rig::home(), name);
        studio_engine::rig::profile_edit(&self.screen.project.peek(), track, &profile)
    }

    /// A preset of more than a block heard on the track it would load on.
    fn heard_level(&self, item: &Item) -> Option<preview::Try> {
        let owner = self.whose(None)?;
        let effect_chains::Owner::Track(track) = owner else { return None };
        if let Some(name) = item.id.strip_prefix(PROFILE) {
            return Some(preview::Try::On(track, vec![self.profile_edit(name, owner)?.into()]));
        }
        let action = self.level_action(item, owner)?;
        let project = self.screen.project.peek();
        let chain = project
            .effects
            .chain(owner)
            .cloned()
            .unwrap_or_else(|| effect_chains::new_chain(owner));
        let (_, chain) = self.screen.presets.peek().apply(&chain, &action).ok()?;
        let edit = effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        };
        Some(preview::Try::On(track, vec![edit.into()]))
    }

    /// The presets kept, by level, and the profiles.
    fn preset_items(&self, path: &[String]) -> Vec<Item> {
        let presets = self.screen.presets.peek();
        let row = |id: &signal::PresetId, name: &str, detail: &str| Item {
            id: format!("{PRESET}{}", id.0),
            name: name.to_owned(),
            kind: Kind::Preset,
            detail: detail.to_owned(),
            tags: vec![detail.to_owned()],
            ..Item::default()
        };
        let profiles = || match self.rig() {
            Some((_, profile)) => Self::files(&profile).profiles(),
            None => Vec::new(),
        };
        match path {
            [] => [
                (BLOCKS, "Blocks", presets.blocks.len()),
                (MODULES, "Modules", presets.modules.len()),
                (LAYERS, "Layers", presets.layers.len()),
                (CHAINS, "Chains", presets.chains.len()),
                (PROFILES, "Profiles", profiles().len()),
            ]
            .into_iter()
            .map(|(id, name, count)| Item {
                id: id.to_owned(),
                name: name.to_owned(),
                detail: count.to_string(),
                opens: true,
                ..Item::default()
            })
            .collect(),
            [level] => match level.as_str() {
                BLOCKS => {
                    let named = |preset: &signal::BlockPreset| {
                        let unnamed = signal::Block {
                            name: String::new(),
                            ..preset.block.clone()
                        };
                        mixer_view_model::inserts::block_name(&unnamed)
                    };
                    presets
                        .blocks
                        .iter()
                        .map(|preset| row(&preset.id, &preset.name, &named(preset)))
                        .collect()
                }
                MODULES => presets
                    .modules
                    .iter()
                    .map(|preset| row(&preset.id, &preset.name, "Module"))
                    .collect(),
                LAYERS => presets.layers.iter().map(|preset| row(&preset.id, &preset.name, "Layer")).collect(),
                CHAINS => presets.chains.iter().map(|preset| row(&preset.id, &preset.name, "Chain")).collect(),
                PROFILES => {
                    let live = self.rig().map(|(_, profile)| profile.name);
                    let rows = profiles().into_iter().map(|name| Item {
                        id: format!("{PROFILE}{name}"),
                        kind: Kind::Preset,
                        detail: "Profile".to_owned(),
                        live: live.as_ref() == Some(&name),
                        name,
                        ..Item::default()
                    });
                    rows.collect()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// The mixes kept in the song.
    fn snapshot_items(&self) -> Vec<Item> {
        let project = self.screen.project.peek();
        let row = |(id, kept): (mix_snapshot::SnapshotId, &mix_snapshot::Snapshot)| Item {
            id: id.0.to_string(),
            name: kept.name.clone(),
            kind: Kind::Snapshot,
            detail: match &kept.scope {
                None => "Whole mix".to_owned(),
                Some(tracks) if tracks.len() == 1 => "1 track".to_owned(),
                Some(tracks) => format!("{} tracks", tracks.len()),
            },
            ..Item::default()
        };
        project.snapshots.all().map(row).collect()
    }

    /// Where what was added last is written down: beside the folders.
    fn recent_file(&self) -> Option<PathBuf> {
        self.folders_file().map(|file| file.with_file_name("browser-recent"))
    }

    /// `rows` with those added last first, the last of them at the top.
    fn recent_first(&self, mut rows: Vec<Item>) -> Vec<Item> {
        let used = self.recent_file().map(|file| recent::kept(&file)).unwrap_or_default();
        let plugins = self.plugins();
        let lately = |item: &Item| {
            let one = self.plugin_of(item)?;
            used.iter().position(|id| {
                let was = plugins.iter().find(|plugin| plugin.is(id));
                was.is_some_and(|was| was.is_a_version_of(&one))
            })
        };
        for row in &mut rows {
            row.recent = lately(row).is_some();
        }
        rows.sort_by_cached_key(|row| lately(row).unwrap_or(usize::MAX));
        rows
    }

    /// Where the folders kept in the browser are written down.
    fn folders_file(&self) -> Option<PathBuf> {
        self.screen.browse_folders.borrow().clone()
    }

    fn folders(&self) -> Vec<PathBuf> {
        self.folders_file().map(|file| folders::kept(&file)).unwrap_or_default()
    }

    fn keep_folders(&self, change: impl FnOnce(&mut Vec<PathBuf>)) {
        let Some(file) = self.folders_file() else { return };
        if let Err(why) = folders::keep(&file, change) {
            self.refuse(why);
        }
        // What's drawn is read again.
        *self.screen.browse_kept.clone().write() += 1;
    }

    /// The sounds in the folders kept that are `what`, a file a row.
    fn sound_items(&self, what: What) -> Vec<Item> {
        let kind = if what == What::Midi { Kind::Midi } else { Kind::Audio };
        folders::sounds(self.screen.browse_sounds, self.folders())
            .iter()
            .filter(|found| found.what == what)
            .map(|found| {
                let name = found
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let folder = found
                    .path
                    .parent()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned());
                let tempo = loop_info::LoopInfo::of_name(&name, 0.0).bpm.filter(|_| what == What::Loop);
                let said = tempo.map(|bpm| format!("{bpm} bpm")).into_iter().chain(folder.clone());
                Item {
                    id: found.path.to_string_lossy().into_owned(),
                    detail: said.collect::<Vec<_>>().join(" · "),
                    name,
                    kind,
                    tags: folder.into_iter().collect(),
                    ..Item::default()
                }
            })
            .collect()
    }

    fn sample_items(&self, path: &[String]) -> Vec<Item> {
        match path {
            [] => [(LOOPS, "Loops", What::Loop), (ONE_SHOTS, "One-shots", What::OneShot)]
                .into_iter()
                .map(|(id, name, what)| Item {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    detail: self.sound_items(what).len().to_string(),
                    opens: true,
                    ..Item::default()
                })
                .collect(),
            [group] if group == LOOPS => self.sound_items(What::Loop),
            [group] if group == ONE_SHOTS => self.sound_items(What::OneShot),
            _ => Vec::new(),
        }
    }

    fn location_items(&self, path: &[String]) -> Vec<Item> {
        let Some((root, inside)) = path.split_first() else {
            let row = |folder: PathBuf| Item {
                name: folder
                    .file_name()
                    .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned()),
                detail: folder.parent().map(|over| over.display().to_string()).unwrap_or_default(),
                id: folder.to_string_lossy().into_owned(),
                opens: true,
                ..Item::default()
            };
            return self.folders().into_iter().map(row).collect();
        };
        folder_items(&inside.iter().fold(PathBuf::from(root), |dir, step| dir.join(step)))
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

impl StudioLibrary {
    /// A folder chosen for the browser to keep: any there is, a drive's too.
    fn ask_for_a_folder(&self) {
        let library = StudioLibrary::of(self.screen.clone(), self.touch);
        let chosen = Callback::new(move |folder: PathBuf| {
            library.keep_folders(|all| {
                if !all.contains(&folder) {
                    all.push(folder);
                }
            });
        });
        let at = std::env::home_dir().or_else(|| self.songs()).unwrap_or_default();
        let mut picking = self.screen.picking;
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::Browser(chosen),
            at,
        }));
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
/// folder is a session), then its audio and image files.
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
                kind: if midi_file::is_midi(&path) { Kind::Midi } else { Kind::Audio },
                detail: ext.to_uppercase(),
                tags: vec![if midi_file::is_midi(&path) { "MIDI" } else { "Audio" }.to_owned()],
                ..Item::default()
            });
        } else if image_item::is_image(&name) {
            files.push(Item {
                id: name.clone(),
                detail: name.rsplit('.').next().unwrap_or_default().to_uppercase(),
                name,
                kind: Kind::File,
                tags: vec!["Image".to_owned()],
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
                group: 0,
            });
        }
        let keeps_folders = self.folders_file().is_some();
        let rows = [
            (INSTRUMENTS, "Instruments", Kind::Instrument, 0),
            (EFFECTS, "Effects", Kind::Block, 0),
            (PLUGINS, "Plug-ins", Kind::Plugin, 0),
            (PRESETS, "Presets", Kind::Preset, 0),
            (LIGHTING, "Lighting effects", Kind::Folder, 1),
            (TEMPLATES, "Templates", Kind::Template, 1),
            (SNAPSHOTS, "Mixes", Kind::Snapshot, 1),
            (FILES, "Songs", Kind::Session, 2),
            (SESSIONS, "Recent", Kind::Recent, 2),
            (SETLISTS, "Setlists", Kind::Setlist, 2),
            (SAMPLES, "Samples", Kind::Audio, 3),
            (MIDI, "MIDI", Kind::Midi, 3),
            (LOCATIONS, "Locations", Kind::Folder, 3),
        ];
        // Lighting effects have somewhere to go in a song with lighting in it.
        let project = self.screen.project.peek();
        let lit = project.items.all().iter().any(|item| item.kind == lighting_item::KIND);
        let rows = rows
            .into_iter()
            .filter(|row| (keeps_folders || row.3 != 3) && (lit || row.0 != LIGHTING));
        out.extend(rows.map(|(id, name, kind, group)| Source {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            group,
        }));
        out
    }

    fn items(&self, source: &str, path: &[String]) -> Vec<Item> {
        let (source, path) = whole(source, path);
        let path = path.as_slice();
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
                let rows = plugin_items(&self.plugins(), &self.screen.presets.peek().blocks, &live, path);
                match path {
                    // On a desktop each keeps its place.
                    [group] if self.touch && (group == EFFECTS || group == INSTRUMENTS) => self.recent_first(rows),
                    _ => rows,
                }
            }
            TEMPLATES if path.is_empty() => template_items(),
            PRESETS => self.preset_items(path),
            SNAPSHOTS if path.is_empty() => self.snapshot_items(),
            SAMPLES => self.sample_items(path),
            MIDI if path.is_empty() => self.sound_items(What::Midi),
            LOCATIONS => self.location_items(path),
            SETLISTS if path.is_empty() => {
                let row = |listed: &setlist_bar::model::Listed| Item {
                    id: listed.id.0.clone(),
                    name: listed.name.clone(),
                    kind: Kind::Setlist,
                    live: listed.shown,
                    ..Item::default()
                };
                self.screen.setlists.peek().iter().map(row).collect()
            }
            LIGHTING => effect_items(&crate::lights_busk::library(&self.screen), path),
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

    /// A sheet up to add something does so at a tap. One up to change an
    /// effect tries others first, and a song or a kept mix is no slip of a
    /// finger's to open.
    fn tap_loads(&self, item: &Item) -> bool {
        let adding = self.touch && self.aimed().is_some_and(|place| !matches!(place, Place::Over(_)));
        adding && matches!(item.kind, Kind::Plugin | Kind::Preset | Kind::Template)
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
        let (source, path) = whole(source, path);
        let path = path.as_slice();
        let heard = match (source, item.kind) {
            (FILES | SAMPLES | MIDI | LOCATIONS, kind) if kind.media() => self
                .media_paths(source, &[(path.to_vec(), item.clone())])
                .first()
                .map(|file| preview::Try::file(file)),
            (PRESETS, Kind::Preset) if item.id.strip_prefix(PRESET).and_then(|id| self.block_preset(id)).is_none() => {
                self.heard_level(item)
            }
            (PLUGINS | PRESETS, Kind::Preset) => item.id.strip_prefix(PRESET).and_then(|id| {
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
        match (source, item.kind) {
            // An effect goes to the lighting item it's let go on, not to the
            // track under it as well.
            (LIGHTING, Kind::Preset) => *self.screen.held_effect.borrow_mut() = Some(item.id.clone()),
            // A picture goes on the timeline, as a recording does.
            (_, Kind::File) => self.press_files(source, &[(path.to_vec(), item.clone())]),
            _ => *self.screen.held_row.borrow_mut() = Some((source.to_owned(), path.to_vec(), item.clone())),
        }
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
        let (source, path) = whole(source, path);
        let path = path.as_slice();
        let tries_more = matches!(source, PLUGINS | PRESETS) && matches!(self.aimed(), Some(Place::Over(_)));
        match (source, item.kind) {
            (RIG, Kind::Preset) => {
                if let Some((_, edit)) = self.rig_edit(path, item) {
                    self.screen.run_action(actions::Action::Effects(edit));
                }
            }
            (PLUGINS | PRESETS | TEMPLATES, _) => self.put_row(source, path, item, None),
            (FILES | LOCATIONS, Kind::File) => self.load_files(source, &[(path.to_vec(), item.clone())], false),
            (_, kind) if kind.media() => self.load_files(source, &[(path.to_vec(), item.clone())], false),
            (FILES | LOCATIONS, Kind::Session) => {
                if let Some(at) = self.media_paths(source, &[(path.to_vec(), item.clone())]).first() {
                    crate::launcher::press_open(&self.screen, &at.to_string_lossy());
                }
            }
            (SNAPSHOTS, _) => {
                if let Ok(id) = item.id.parse() {
                    let recall = mix_snapshot::SnapshotAction::RecallSnapshot {
                        id: mix_snapshot::SnapshotId(id),
                        scope: None,
                        only: None,
                    };
                    self.screen.run_action(actions::Action::MixSnapshot(recall));
                }
            }
            (SETLISTS, _) => {
                let picked = self.screen.setlists.peek().iter().find(|listed| listed.id.0 == item.id).cloned();
                if let Some(open) = picked.as_ref().and_then(setlist_bar::model::pick_setlist) {
                    self.screen.perform(open);
                }
            }
            (LIGHTING, Kind::Preset) => self.add_effect(&item.id),
            (SESSIONS, Kind::Session) => crate::launcher::press_open(&self.screen, &item.id),
            _ => tracing::info!(item = %item.name, "browser: loading this kind isn't in yet"),
        }
        // A sheet has done what it came up for.
        if self.touch && !tries_more {
            self.leave_target();
        }
    }

    fn acts(&self, source: &str, path: &[String], picked: Option<&Item>) -> Vec<Act> {
        let (source, path) = whole(source, path);
        let path = path.as_slice();
        let act = |id: &str, label: &str, asks: Option<String>| Act {
            id: id.to_owned(),
            label: label.to_owned(),
            asks,
        };
        match (source, path, picked) {
            (SNAPSHOTS, _, None) => {
                let count = self.screen.project.peek().snapshots.all().count();
                return vec![act(KEEP_MIX, "Keep this mix", Some(format!("Mix {}", count + 1)))];
            }
            (SNAPSHOTS, _, Some(_)) => return vec![act(COMPARE_MIX, "Compare…", None)],
            (LOCATIONS | SAMPLES | MIDI, [], None) => return vec![act(ADD_FOLDER, "Add a folder…", None)],
            (LOCATIONS, [_], None) => return vec![act(FORGET_FOLDER, "Take it off the list", None)],
            (PLUGINS, ..) => {}
            (PRESETS, _, Some(item)) if item.id.starts_with(PRESET) => {}
            _ => return Vec::new(),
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
        let (source, path) = whole(source, path);
        let path = path.as_slice();
        match (act, name.clone()) {
            (KEEP_MIX, Some(name)) => {
                let last = self.screen.project.peek().snapshots.all().map(|(id, _)| id.0).max();
                let take = mix_snapshot::SnapshotAction::TakeSnapshot {
                    id: mix_snapshot::SnapshotId(last.unwrap_or(0) + 1),
                    name,
                    scope: None,
                    only: None,
                    parent: None,
                };
                return self.screen.run_action(actions::Action::MixSnapshot(take));
            }
            (COMPARE_MIX, _) => return self.screen.run_command(key_bindings::Command::MixVersions),
            (ADD_FOLDER, _) => return self.ask_for_a_folder(),
            (FORGET_FOLDER, _) => {
                let Some(folder) = path.first().map(PathBuf::from) else { return };
                return self.keep_folders(|all| all.retain(|each| *each != folder));
            }
            _ => {}
        }
        if source != PLUGINS && source != PRESETS {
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
        // Its own top is the source's.
        let above = usize::from(matches!(source, EFFECTS | INSTRUMENTS));
        let (source, path) = whole(source, path);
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
            .skip(above)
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
            [("Effects", "1"), ("Instruments", "1"), ("FabFilter", "1"), ("u-he", "1")]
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
    fn lighting_effects_are_listed_by_what_they_are() {
        let effect = |name: &str, tags: &[&str]| (name.to_owned(), tags.iter().map(|tag| (*tag).to_owned()).collect());
        let effects = [
            effect("circle", &["move", "light"]),
            effect("kick floor", &["hit"]),
            effect("sway", &["move"]),
            effect("odd", &[]),
        ];
        let said = |path: &[&str]| {
            let path: Vec<String> = path.iter().map(|step| (*step).to_owned()).collect();
            names(&effect_items(&effects, &path)).join(" ")
        };
        assert_eq!(said(&[]), "Hit Move Other");
        assert_eq!(said(&["move"]), "circle sway");
        assert_eq!(effect_items(&effects, &["move".to_owned()])[0].detail, "light");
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
        std::fs::write(dir.join("Cover.PNG"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        let items = folder_items(&dir);
        let seen: Vec<(&str, Kind, bool)> = items.iter().map(|item| (item.name.as_str(), item.kind, item.opens)).collect();
        assert_eq!(
            seen,
            [
                ("Demos", Kind::Folder, true),
                ("Song A", Kind::Session, false),
                ("Cover.PNG", Kind::File, false),
                ("take.wav", Kind::Audio, false)
            ],
            "folders and sessions, then audio and images; nothing else"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
