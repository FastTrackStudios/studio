//! What the FX Bay shows and what each gesture sends, as plain values:
//! a row per effect ([`rows`]), grouped by plug-in ([`groups`]), the rows a
//! filter keeps ([`filtered`]), and the actions a bypass, a removal, a
//! replacement and a press ask for.

use actions::Action;
use effect_chains::{EffectsAction, Owner};
use mixer_view_model::inserts::{block_name, effect_name, product};
use plugin_host::{Descriptor, Format};
use project::ProjectState;
use signal::{Block, BlockKind, ChainAction};
use timeline::{Pick, TimelineAction};
use track::TrackId;

/// What kind of plug-in an effect is, as its column says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// One of Studio's own, compiled in.
    BuiltIn,
    Vst3,
    Clap,
    Au,
    Vst,
    Lv2,
    Js,
}

impl Kind {
    /// Every kind, in the order the filter offers them.
    pub const ALL: [Kind; 7] = [Kind::BuiltIn, Kind::Vst3, Kind::Clap, Kind::Au, Kind::Vst, Kind::Lv2, Kind::Js];

    /// The kind of a block's processor.
    #[must_use]
    pub fn of(kind: &BlockKind) -> Kind {
        match kind.processor().format {
            Format::BuiltIn => Kind::BuiltIn,
            Format::Vst3 => Kind::Vst3,
            Format::Clap => Kind::Clap,
            Format::Au => Kind::Au,
            Format::Vst => Kind::Vst,
            Format::Lv2 => Kind::Lv2,
            Format::Js => Kind::Js,
        }
    }

    /// As a person reads it: `VST3`, `Built-in`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Kind::BuiltIn => "Built-in",
            Kind::Vst3 => "VST3",
            Kind::Clap => "CLAP",
            Kind::Au => "AU",
            Kind::Vst => "VST",
            Kind::Lv2 => "LV2",
            Kind::Js => "JS",
        }
    }
}

/// One effect, where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct FxRow {
    pub owner: Owner,
    /// The track it's on (an input's or an item's track too); none on the
    /// master or the monitoring chain.
    pub track: Option<TrackId>,
    /// Where it is, in words: `Kick`, `Kick · input`, `Kick · item 12`, `Master`.
    pub place: String,
    /// The track's colour, `0xRRGGBB`, if it has one.
    pub colour: Option<u32>,
    /// Its layer in the chain, and its place in it from 1.
    pub layer: String,
    pub slot: usize,
    /// Its block's id in the layer: what every action names it by.
    pub block: String,
    /// What a person calls it: its own name, else its plug-in's.
    pub name: String,
    /// The plug-in it runs (`vst3:…`, `fts:eq`): what the bay groups by.
    pub processor: String,
    /// The plug-in's own name, for a group's heading.
    pub plugin: String,
    pub kind: Kind,
    pub bypassed: bool,
    /// Unloaded: takes no processing (a track effect's "offline").
    pub offline: bool,
}

/// One plug-in and every instance of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub processor: String,
    pub plugin: String,
    pub kind: Kind,
    pub rows: Vec<FxRow>,
}

impl Group {
    /// Every instance switched off.
    #[must_use]
    pub fn all_bypassed(&self) -> bool {
        self.rows.iter().all(|row| row.bypassed)
    }
}

/// Every effect of `project`, owner by owner (tracks in order, then their
/// inputs, items, the master, monitoring), each chain's layers in order.
#[must_use]
pub fn rows(project: &ProjectState) -> Vec<FxRow> {
    let name_of = |track: TrackId| {
        project
            .tracks
            .get(track)
            .map_or_else(|| format!("Track {}", track.0), |track| track.name.clone())
    };
    let mut rows = Vec::new();
    for owned in project.effects.chains() {
        let (track, place) = match owned.owner {
            Owner::Track(track) => (Some(track), name_of(track)),
            Owner::Input(track) => (Some(track), format!("{} · input", name_of(track))),
            Owner::Item(item) => {
                let track = project.items.get(item).map(|it| it.track);
                (
                    track,
                    format!("{} · item {}", track.map_or_else(|| "No track".to_owned(), name_of), item.0),
                )
            }
            Owner::Master => (None, "Master".to_owned()),
            Owner::Monitoring => (None, "Monitoring".to_owned()),
        };
        let colour = track.and_then(|track| project.mixer.look(track).color);
        for layer in &owned.chain.lanes {
            for (at, block) in layer.blocks.iter().enumerate() {
                let plugin = plugin_name(block);
                let processor = block.kind.processor().to_string();
                let called = block_name(block);
                rows.push(FxRow {
                    owner: owned.owner,
                    track,
                    place: place.clone(),
                    colour,
                    layer: layer.name.clone(),
                    slot: at + 1,
                    block: block.id.clone(),
                    // Nothing but its id to call it by: its plug-in's name.
                    name: if called == processor { plugin.clone() } else { called },
                    processor,
                    plugin,
                    kind: Kind::of(&block.kind),
                    bypassed: block.bypass,
                    offline: block.unloaded,
                });
            }
        }
    }
    rows
}

/// What a person calls a block's plug-in, as the mixer does: a built-in's
/// name (`EQ`), or a plug-in's own. A song from elsewhere may hold only the
/// plug-in's id: then the name its host listed the block under, if it's
/// still that.
fn plugin_name(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(name) => match effect_name(&block.kind.processor().to_string()) {
            offered if offered.ends_with(name.as_str()) => name.clone(),
            offered => offered.to_owned(),
        },
        BlockKind::Plugin(plugin) if !plugin.name.is_empty() && plugin.name != plugin.id => product(&plugin.name).to_owned(),
        BlockKind::Plugin(plugin) => match product(&block.name) {
            listed if listed != block.name => listed.to_owned(),
            _ => plugin.id.clone(),
        },
    }
}

/// The rows whose name, plug-in or place holds `text` (any case), of
/// `kind` when one is given.
#[must_use]
pub fn filtered(rows: &[FxRow], text: &str, kind: Option<Kind>) -> Vec<FxRow> {
    let text = text.trim().to_lowercase();
    let holds = |row: &FxRow| {
        [&row.name, &row.plugin, &row.place]
            .iter()
            .any(|said| said.to_lowercase().contains(&text))
    };
    rows.iter()
        .filter(|row| kind.is_none_or(|kind| row.kind == kind) && (text.is_empty() || holds(row)))
        .cloned()
        .collect()
}

/// The rows by plug-in, the plug-ins by name (any case), each one's
/// instances in the order they came.
#[must_use]
pub fn groups(rows: &[FxRow]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for row in rows {
        match groups.iter_mut().find(|group| group.processor == row.processor) {
            Some(group) => {
                // One of them may know the plug-in's name where the first didn't.
                if group.processor.ends_with(&group.plugin) {
                    group.plugin.clone_from(&row.plugin);
                }
                group.rows.push(row.clone());
            }
            None => groups.push(Group {
                processor: row.processor.clone(),
                plugin: row.plugin.clone(),
                kind: row.kind,
                rows: vec![row.clone()],
            }),
        }
    }
    groups.sort_by(|a, b| {
        a.plugin
            .to_lowercase()
            .cmp(&b.plugin.to_lowercase())
            .then_with(|| a.processor.cmp(&b.processor))
    });
    groups
}

fn on(row: &FxRow, action: ChainAction) -> Action {
    EffectsAction { owner: row.owner, action }.into()
}

/// `rows` switched off (`bypass`) or on, each already so left alone: one
/// gesture for one row or a whole group.
#[must_use]
pub fn bypass(rows: &[FxRow], bypass: bool) -> Vec<Action> {
    rows.iter()
        .filter(|row| row.bypassed != bypass)
        .map(|row| {
            on(
                row,
                ChainAction::BypassBlock {
                    layer: row.layer.clone(),
                    block: row.block.clone(),
                    bypass,
                },
            )
        })
        .collect()
}

/// `rows` taken out of their chains.
#[must_use]
pub fn remove(rows: &[FxRow]) -> Vec<Action> {
    rows.iter()
        .map(|row| {
            on(
                row,
                ChainAction::RemoveBlock {
                    layer: row.layer.clone(),
                    block: row.block.clone(),
                },
            )
        })
        .collect()
}

/// Every one of `rows` running `with` instead: each keeps its place,
/// bypass and wet; its settings go (the chain's rule for a replaced block).
/// Nothing for a row already running it.
#[must_use]
pub fn replace(rows: &[FxRow], with: &Descriptor) -> Vec<Action> {
    let kind = BlockKind::from_processor(&with.id, with.name.clone());
    let processor = with.id.to_string();
    rows.iter()
        .filter(|row| row.processor != processor)
        .map(|row| {
            on(
                row,
                ChainAction::ReplaceBlock {
                    layer: row.layer.clone(),
                    block: row.block.clone(),
                    kind: kind.clone(),
                    name: String::new(),
                    state: None,
                },
            )
        })
        .collect()
}

/// What a press on a row asks: its track picked, alone, so its chain is
/// the one shown. Nothing for the master's or monitoring's.
#[must_use]
pub fn focus(row: &FxRow) -> Option<Action> {
    row.track.map(|track| {
        TimelineAction::SelectTracks {
            tracks: vec![track],
            how: Pick::Only,
        }
        .into()
    })
}

/// The installed plug-ins whose name or vendor holds `text`, by name.
#[must_use]
pub fn replacements(installed: &[Descriptor], text: &str) -> Vec<Descriptor> {
    let text = text.trim().to_lowercase();
    let mut found: Vec<Descriptor> = installed
        .iter()
        .filter(|plugin| text.is_empty() || plugin.name.to_lowercase().contains(&text) || plugin.vendor.to_lowercase().contains(&text))
        .cloned()
        .collect();
    found.sort_by_key(|plugin| plugin.name.to_lowercase());
    found
}

/// `0xRRGGBB` as CSS: `#rrggbb`.
#[must_use]
pub fn css_colour(colour: u32) -> String {
    format!("#{:06x}", colour & 0x00ff_ffff)
}
