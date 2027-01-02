//! The inserts over a strip: each effect of its chain as a row, and what
//! every gesture on one asks for: added, bypassed, dragged to another place
//! or another strip, copied, replaced, its settings saved and loaded.
//!
//! - [`add_menu`]: Session's own effects to add, a mix's most used first.
//! - [`menu`]: one insert's list; [`chain_menu`]: the whole chain's.
//! - [`dropped`]: a row let go over a place on a strip, moved or copied.
//!
//! Each is one step (`effects.*`, `presets.*`), the same an agent sends; what
//! only the screen does (open its window, type a preset's name) is an
//! [`Ask`].

use std::collections::BTreeMap;

use automation::{AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, Envelope, EnvelopeId, Pool, PoolId};
use effect_chains::{BlockId, EffectsAction, EffectsMove, Owner};
use parameters::{Address, Holder};
use plugin_host::PluginId;
use project::{ProjectAction, ProjectState};
use signal::{Block, BlockKind, ChainAction, MAIN, PresetAction, PresetId, Presets};
use track::TrackId;

use crate::Edit;
use crate::list::{MOST, Row, folded};

/// What a choice in an insert's list asks of the screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Meter(TrackId),
    MixVersions,
    PunchPreview(Address),
    PrintPath(TrackId),
    /// Open the render form over the strips picked here.
    RenderStems(Vec<TrackId>),
    TransferMix,
    CompareInserts(Owner),
    /// Every EQ and gain between a track and the master, in a panel.
    TraceSound(TrackId),
    ShowOnly(TrackId, bool),
    Replace(Option<BlockId>),
    Freeze(TrackId),
    Edit(Edit),
    /// These blocks of a chain copied to the end of each of these, by
    /// [`copied`] once it's picked: a plug-in's state is long, and a list
    /// offers every track.
    Copy {
        blocks: Vec<BlockId>,
        onto: Vec<Owner>,
    },
    /// This block added, its window opened with it.
    Added(BlockId, Edit),
    /// These tracks measured and brought to a loudness, by the engine.
    Stage(gain_staging::MatchLoudness),
    /// Its window: the face of one of ours, a plug-in's own editor.
    Open(BlockId),
    /// Its controls shown in the strip, under its row, or put away.
    Controls(BlockId),
    /// What the mixer's faders are: the sends to a track, or the tracks'
    /// own levels ([`crate::faders`]).
    Faders(Option<TrackId>),
    /// A control of a strip's given to a controller's, or taken from it.
    Learn(mixer::StripId, crate::hit::Control, crate::learn::Learn),
    /// Show the parameter links of all groups.
    GroupMatrix,
    /// A name for a preset of the block, or of the whole chain, typed.
    NamePreset(Option<BlockId>),
    /// The browser, for something to go there.
    Browse(crate::placement::Place),
}

/// The effects a strip offers to add, as `(id, name)`: what a mix is made
/// with first, then what plays a sound.
pub const OFFERED: [(&str, &str); 21] = [
    ("fts:eq", "EQ"),
    ("fts:comp", "Compressor"),
    ("fts:saturation", "Saturation"),
    ("fts:de-esser", "De-esser"),
    ("fts:gate", "Gate"),
    ("fts:limiter", "Limiter"),
    ("fts:bass-channel", "Bass Channel"),
    ("fts:master-limiter", "True peak limiter"),
    ("fts:transient", "Transient"),
    ("fts:bass-enhancer", "Bass enhancer"),
    ("fts:reverb", "Reverb"),
    ("fts:delay", "Delay"),
    ("fts:modulation", "Modulation"),
    ("fts:pitch-correction", "Tuning"),
    ("fts:pitch", "Pitch"),
    ("fts:unison", "Unison"),
    ("fts:mic-modeling", "Microphone"),
    ("fts:amp-sim", "Amp"),
    ("fts:cab", "Cabinet"),
    ("fts:drum-trigger", "Drum trigger"),
    ("fts:layers", "Drum kit"),
];

/// The MIDI effects a track offers to add: what changes its notes on their
/// way to the instrument.
pub const NOTE_EFFECTS: [(&str, &str); 10] = [
    ("fts:arpeggiator", "Arpeggiator"),
    ("fts:note-chord", "Chord"),
    ("fts:note-scale", "Scale"),
    ("fts:note-transpose", "Transpose"),
    ("fts:note-velocity", "Velocity curve"),
    ("fts:note-length", "Note length"),
    ("fts:note-repeat", "Note repeat"),
    ("fts:note-echo", "Note echo"),
    ("fts:note-random", "Note random"),
    ("fts:note-filter", "Note filter"),
];

/// What some of ours were called before: a block that was given its effect's
/// name then still has it.
const FORMERLY: [(&str, &str); 4] = [
    ("fts:transient", "Transient shaper"),
    ("fts:pitch-correction", "Pitch correction"),
    ("fts:mic-modeling", "Mic modelling"),
    ("fts:bass-enhancer", "Bass Enhancer"),
];

/// What an effect is called: ours by its name, another's by its own.
#[must_use]
pub fn effect_name(processor: &str) -> &str {
    OFFERED
        .iter()
        .chain(&NOTE_EFFECTS)
        .find(|(id, _)| *id == processor)
        .map_or(processor, |(_, name)| name)
}

/// The name a block's row shows: the one it was given, else its effect's.
#[must_use]
pub fn block_name(block: &Block) -> String {
    let given = block.name.trim();
    let processor = block.kind.processor().to_string();
    // A block of ours named by its id (`eq`) wasn't named by anyone.
    if given.is_empty() || processor.strip_prefix("fts:") == Some(given) || FORMERLY.contains(&(&processor, given)) {
        return match &block.kind {
            BlockKind::Plugin(plugin) if !plugin.name.is_empty() => product(&plugin.name).to_owned(),
            _ => effect_name(&processor).to_owned(),
        };
    }
    product(given).to_owned()
}

/// A plug-in's own name in what a host lists it as: `Comp 3` of
/// `VST3: Comp 3 (Maker)`. A name nobody's host wrote stays as it is.
fn product(listed: &str) -> &str {
    const FORMATS: [&str; 9] = ["VST3", "VST3i", "VST", "VSTi", "CLAP", "CLAPi", "AU", "AUi", "AAX"];
    let Some((_, name)) = listed.split_once(": ").filter(|(format, _)| FORMATS.contains(format)) else {
        return listed;
    };
    match name.find(" (") {
        Some(maker) if maker > 0 && name.ends_with(')') => &name[..maker],
        _ => name,
    }
}

pub(crate) fn effects(owner: Owner, action: ChainAction) -> ProjectAction {
    ProjectAction::Effects(EffectsAction { owner, action })
}

/// The layer an effect is added to: the chain's first.
pub(crate) fn first_layer(project: &ProjectState, owner: Owner) -> String {
    project
        .effects
        .chain(owner)
        .and_then(|chain| chain.lanes.first())
        .map_or_else(|| MAIN.to_owned(), |layer| layer.name.clone())
}

/// Effect `processor` (`fts:eq`) added at the end of `owner`'s chain, and
/// the block it will be; none for an id that names no effect.
#[must_use]
pub fn add(project: &ProjectState, owner: Owner, processor: &str) -> Option<(BlockId, Edit)> {
    let id = PluginId::parse(processor).ok()?;
    let number = project.next_block();
    let block = Block::new(number.to_string(), BlockKind::from_processor(&id, effect_name(processor)));
    let add = ChainAction::AddBlock {
        layer: first_layer(project, owner),
        block,
        at: None,
    };
    Some((BlockId(number), Edit::Project(effects(owner, add))))
}

/// The insert menu's key choices in a single, filterable list.
pub fn key_choices(project: &ProjectState, slot: u64) -> Option<(String, Vec<Row>)> {
    let (owner, _, block) = project.effects.block(slot)?;
    let Row::Sub(title, rows) = crate::keying::rows(project, owner, block)? else {
        return None;
    };
    fn flatten(rows: Vec<Row<Ask>>, out: &mut Vec<Row>) {
        for row in rows {
            match row {
                Row::Pick {
                    label,
                    checked,
                    edit: Ask::Edit(edit),
                } => out.push(Row::Pick { label, checked, edit }),
                Row::Sub(_, rows) => flatten(rows, out),
                Row::Dim(why) => out.push(Row::Dim(why)),
                _ => {}
            }
        }
    }
    let mut choices = Vec::new();
    flatten(rows, &mut choices);
    Some((title, choices))
}

/// The list the empty slot opens.
#[must_use]
pub fn add_menu(project: &ProjectState, owner: Owner, presets: &Presets) -> Vec<Row<Ask>> {
    let offer = |offered: &[(&str, &str)]| -> Vec<Row<Ask>> {
        let offer = |(id, name): &(&str, &str)| {
            add(project, owner, id).map(|(block, edit)| Row::Pick {
                label: (*name).into(),
                checked: false,
                edit: Ask::Added(block, edit),
            })
        };
        offered.iter().filter_map(offer).collect()
    };
    let mut rows = offer(&OFFERED);
    let more = rows.split_off(MOST);
    rows.push(Row::Sub("More".into(), more));
    // Only a track has notes on their way to an instrument.
    if matches!(owner, Owner::Track(_)) {
        rows.push(Row::Sub("MIDI effects".into(), offer(&NOTE_EFFECTS)));
    }
    rows.push(Row::Separator);
    rows.push(Row::Sub("Chain presets".into(), chain_presets(owner, presets)));
    rows.push(browse("Browse…", crate::placement::Place::On(owner)));
    rows
}

fn browse(label: &str, place: crate::placement::Place) -> Row<Ask> {
    Row::Pick {
        label: label.into(),
        checked: false,
        edit: Ask::Browse(place),
    }
}

/// What a strip's count of effects opens: every one of `owner`'s chain by
/// its whole name, ticked while it's on; picking one opens its window.
#[must_use]
pub fn effects_menu(project: &ProjectState, owner: Owner) -> Vec<Row<Ask>> {
    let mut rows: Vec<Row<Ask>> = crate::fx_rows(project, owner)
        .into_iter()
        .map(|row| Row::Pick {
            label: row.name,
            checked: row.enabled,
            edit: Ask::Open(row.slot),
        })
        .collect();
    if let Some(print) = Print::of(project, owner) {
        rows.push(Row::Separator);
        rows.push(Row::Dim(print.says().into()));
    }
    rows
}

/// A track's printed audio: what it plays in place of its effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Print {
    /// The print plays.
    Playing,
    /// It plays, and something of the track's changed after it was made.
    Old,
    /// It's there, muted: the effects play.
    Off,
}

impl Print {
    #[must_use]
    pub fn of(project: &ProjectState, owner: Owner) -> Option<Print> {
        let Owner::Track(id) = owner else { return None };
        let print = project.items.on(id).find(|item| project::prints::printed(item))?;
        Some(match print.muted {
            true => Print::Off,
            false if project::prints::stale(print) => Print::Old,
            false => Print::Playing,
        })
    }

    #[must_use]
    pub fn says(self) -> &'static str {
        match self {
            Print::Playing => "Printed",
            Print::Old => "Old print",
            Print::Off => "Print off",
        }
    }
}

/// Block `id` of the song: whose, its layer, its place there, and itself.
fn found(project: &ProjectState, id: BlockId) -> Option<(Owner, String, usize, Block)> {
    let (owner, layer, block) = project.effects.block(id.0)?;
    let blocks = &project.effects.chain(owner)?.lanes.iter().find(|each| each.name == layer)?.blocks;
    Some((
        owner,
        layer.to_owned(),
        blocks.iter().position(|each| each.id == block.id)?,
        block.clone(),
    ))
}

/// The block switched off, or on.
#[must_use]
pub fn toggle_bypass(project: &ProjectState, id: BlockId) -> Option<Edit> {
    let (owner, layer, _, block) = found(project, id)?;
    Some(Edit::Project(effects(
        owner,
        ChainAction::BypassBlock {
            layer,
            block: block.id,
            bypass: !block.bypass,
        },
    )))
}

/// Where block `id` goes when it's let go in the gap before `onto`'s listed
/// insert `row`: its place in the layer it lands in ([`dropped`]), its own or
/// another chain's first. A gap past that layer's last is its end, though
/// another layer's rows follow. A layer holds more than is listed: what ours
/// took the place of ([`crate::originals`]).
#[must_use]
pub fn place_of(project: &ProjectState, id: BlockId, onto: Owner, row: usize) -> usize {
    let layer = match project.effects.block(id.0) {
        Some((owner, layer, _)) if owner == onto => layer.to_owned(),
        _ => first_layer(project, onto),
    };
    let lanes = project.effects.chain(onto).map(|chain| &chain.lanes);
    let Some(layer) = lanes.and_then(|lanes| lanes.iter().find(|each| each.name == layer)) else {
        return 0;
    };
    let after = crate::fx_rows(project, onto).into_iter().skip(row);
    let mut places = after.filter_map(|next| layer.blocks.iter().position(|block| block.id == next.guid));
    places.next().unwrap_or(layer.blocks.len())
}

/// The block let go at place `to` of `onto`'s chain (its last when there's
/// none so far): moved there, or a copy of it with its settings and its
/// automation.
#[must_use]
pub fn dropped(project: &ProjectState, id: BlockId, onto: Owner, to: usize, copy: bool) -> Option<Edit> {
    let (owner, layer, at, block) = found(project, id)?;
    if copy {
        let id = project.next_block().to_string();
        let layer = if onto == owner { layer } else { first_layer(project, onto) };
        let add = ChainAction::AddBlock {
            layer,
            block: Block {
                id: id.clone(),
                ..block.clone()
            },
            at: Some(to as u32),
        };
        let placed = [(&block, owner, onto, id)];
        let mut copying = effect_keying::rekeyed(project, vec![effects(onto, add)], &placed);
        copying.extend(rides_copied(project, &placed));
        return Some(step(copying));
    }
    if onto != owner {
        let action = EffectsMove::MoveBlockToChain {
            block: block.id.clone(),
            owner: onto,
            layer: Some(first_layer(project, onto)),
            at: Some(to as u32),
        };
        let mut moving = effect_keying::sends_gone(project, owner, &[&block]);
        moving.push(ProjectAction::EffectsMove(action));
        let placed = [(&block, owner, onto, block.id.clone())];
        return Some(step(effect_keying::rekeyed(project, moving, &placed)));
    }
    // A place is a gap between rows: past itself, one less once it's out.
    let to = if to > at { to - 1 } else { to };
    (to != at).then(|| {
        Edit::Project(effects(
            owner,
            ChainAction::MoveBlock {
                layer,
                block: block.id,
                to: to as u32,
                to_layer: None,
            },
        ))
    })
}

/// `actions` as one step, the one alone as itself.
pub(crate) fn step(mut actions: Vec<ProjectAction>) -> Edit {
    match actions.len() {
        1 => Edit::Project(actions.remove(0)),
        _ => Edit::Together(actions),
    }
}

/// The automation drawn on each `(block of the song, its chain, the one it's
/// copied to, its id there)`, for the copy: its envelopes and the automation
/// items on them, of curves of their own, so drawing on the copy leaves the
/// first as it was.
fn rides_copied(project: &ProjectState, placed: &[(&Block, Owner, Owner, String)]) -> Vec<ProjectAction> {
    mapped_rides(project, placed, |_, ride| Some(ride.target.parameter.clone()))
}

/// Copy matching automation in one allocation pass, keeping pooled curves independent of the originals.
pub fn mapped_rides(
    project: &ProjectState,
    placed: &[(&Block, Owner, Owner, String)],
    mut map: impl FnMut(&Block, &Envelope) -> Option<parameters::ParameterId>,
) -> Vec<ProjectAction> {
    let past = |last: Option<u64>| last.unwrap_or(0) + 1;
    let (automation, items) = (&project.automation, &project.automation_items);
    let mut envelope = past(automation.envelopes().iter().map(|each| each.id.0).max());
    let mut pool = past(items.pools().iter().map(|each| each.id.0).max());
    let mut item = past(items.items().iter().map(|each| each.id.0).max());
    let mut actions = Vec::new();
    for (block, _, _, copy) in placed {
        let (Ok(from), Ok(to)) = (block.id.parse::<u64>(), copy.parse::<u64>()) else {
            continue;
        };
        for ride in automation
            .envelopes()
            .iter()
            .filter(|ride| ride.target.holder == Holder::Slot(from))
        {
            let Some(parameter) = map(block, ride) else { continue };
            let onto = EnvelopeId(taken(&mut envelope));
            let drawn = Envelope {
                id: onto,
                target: Address {
                    holder: Holder::Slot(to),
                    parameter,
                },
                ..ride.clone()
            };
            actions.push(AutomationAction::AddEnvelope { envelope: drawn }.into());
            // Items that share a curve share one in the copy too.
            let mut curves: BTreeMap<PoolId, PoolId> = BTreeMap::new();
            for placed in items.on(ride.id) {
                let Some(curve) = items.pool(placed.pool) else { continue };
                let shared = *curves.entry(curve.id).or_insert_with(|| {
                    let id = PoolId(taken(&mut pool));
                    let curve = Pool { id, ..curve.clone() };
                    actions.push(AutomationItemAction::AddPool { pool: curve }.into());
                    id
                });
                let copy = AutomationItem {
                    id: AutomationItemId(taken(&mut item)),
                    envelope: onto,
                    pool: shared,
                    ..*placed
                };
                actions.push(AutomationItemAction::AddAutomationItem { item: copy }.into());
            }
        }
    }
    actions
}

/// The number `next` is, taken: the one after it is next.
fn taken(next: &mut u64) -> u64 {
    let number = *next;
    *next += 1;
    number
}

/// `blocks` of `from`'s copied to the end of each of `onto`, in their
/// order and with their automation, as one step.
#[must_use]
pub fn copied(project: &ProjectState, blocks: &[BlockId], onto: &[Owner]) -> Edit {
    let blocks: Vec<(Owner, &Block)> = blocks
        .iter()
        .filter_map(|id| project.effects.block(id.0).map(|(owner, _, block)| (owner, block)))
        .collect();
    let mut number = project.next_block();
    let mut actions = Vec::new();
    let mut placed = Vec::new();
    for owner in onto {
        for (from, block) in blocks.iter().copied() {
            placed.push((block, from, *owner, number.to_string()));
            let block = Block {
                id: number.to_string(),
                ..block.clone()
            };
            actions.push(effects(
                *owner,
                ChainAction::AddBlock {
                    layer: first_layer(project, *owner),
                    block,
                    at: None,
                },
            ));
            number += 1;
        }
    }
    let mut copying = effect_keying::rekeyed(project, actions, &placed);
    copying.extend(rides_copied(project, &placed));
    Edit::Together(copying)
}

/// `blocks` taken off `owner`'s chain, with the sends that keyed only them.
pub(crate) fn removed(project: &ProjectState, owner: Owner, blocks: &[(String, Block)]) -> Vec<ProjectAction> {
    let going: Vec<&Block> = blocks.iter().map(|(_, block)| block).collect();
    let mut actions = effect_keying::sends_gone(project, owner, &going);
    actions.extend(blocks.iter().map(|(layer, block)| {
        effects(
            owner,
            ChainAction::RemoveBlock {
                layer: layer.clone(),
                block: block.id.clone(),
            },
        )
    }));
    actions
}

/// Where a chain's blocks may be copied: every other track picked at once,
/// then any one track.
fn copy_rows(project: &ProjectState, from: Owner, blocks: &[BlockId], picked: &[TrackId]) -> Vec<Row<Ask>> {
    let copy = |onto: Vec<Owner>| Ask::Copy {
        blocks: blocks.to_vec(),
        onto,
    };
    let others: Vec<Owner> = picked
        .iter()
        .map(|track| Owner::Track(*track))
        .filter(|owner| *owner != from)
        .collect();
    let mut rows = Vec::new();
    if !others.is_empty() {
        let label = format!("The {} selected tracks", others.len());
        let label = if others.len() == 1 { "The selected track".into() } else { label };
        rows.push(Row::Pick {
            label,
            checked: false,
            edit: copy(others),
        });
        rows.push(Row::Separator);
    }
    let every = project.tracks.all().iter().filter(|track| Owner::Track(track.id) != from);
    let every: Vec<Row<Ask>> = every
        .map(|track| Row::Pick {
            label: track.name.clone(),
            checked: false,
            edit: copy(vec![Owner::Track(track.id)]),
        })
        .collect();
    if every.is_empty() {
        rows.push(Row::Dim("No other track".into()));
    }
    rows.extend(folded(every, MOST));
    rows
}

/// The presets of the block's own effect, to load over its settings.
fn block_presets(owner: Owner, layer: &str, block: &Block, presets: &Presets) -> Vec<Row<Ask>> {
    let own = presets
        .blocks
        .iter()
        .filter(|preset| preset.block.kind.processor() == block.kind.processor());
    let load = |id: &PresetId| PresetAction::LoadBlockPreset {
        id: id.clone(),
        owner: preset_owner(owner),
        layer: layer.into(),
        block: block.id.clone(),
    };
    let rows: Vec<Row<Ask>> = own
        .map(|preset| Row::Pick {
            label: preset.name.clone(),
            checked: false,
            edit: Ask::Edit(Edit::Preset(load(&preset.id))),
        })
        .collect();
    if rows.is_empty() {
        vec![Row::Dim("None saved".into())]
    } else {
        folded(rows, MOST)
    }
}

fn chain_presets(owner: Owner, presets: &Presets) -> Vec<Row<Ask>> {
    let load = |id: &PresetId| PresetAction::LoadChainPreset {
        id: id.clone(),
        owner: preset_owner(owner),
    };
    let rows: Vec<Row<Ask>> = presets
        .chains
        .iter()
        .map(|preset| Row::Pick {
            label: preset.name.clone(),
            checked: false,
            edit: Ask::Edit(Edit::Preset(load(&preset.id))),
        })
        .collect();
    if rows.is_empty() {
        vec![Row::Dim("None saved".into())]
    } else {
        folded(rows, MOST)
    }
}

/// The presets' name for an owner.
#[must_use]
pub fn preset_owner(owner: Owner) -> signal::Owner {
    match owner {
        Owner::Track(track) => signal::Owner::Track(track.0),
        Owner::Input(track) => signal::Owner::Input(track.0),
        Owner::Item(item) => signal::Owner::Item(item.0),
        Owner::Master => signal::Owner::Master,
        Owner::Monitoring => signal::Owner::Monitoring,
        Owner::Mastering => signal::Owner::Mastering,
    }
}

/// A preset of the block's settings, or of the whole chain, saved as `name`;
/// none for no name. Its id is the first free one of that name.
#[must_use]
pub fn save(project: &ProjectState, owner: Owner, block: Option<BlockId>, name: &str, presets: &Presets) -> Option<Edit> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let base = format!("{}-{}", if block.is_some() { "block" } else { "chain" }, words.join("-"));
    let taken = |id: &PresetId| {
        presets
            .blocks
            .iter()
            .map(|preset| &preset.id)
            .chain(presets.chains.iter().map(|preset| &preset.id))
            .any(|each| each == id)
    };
    let id = std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .map(PresetId)
        .find(|id| !taken(id))?;
    let (name, owner) = (name.to_owned(), preset_owner(owner));
    Some(Edit::Preset(match block {
        None => PresetAction::SaveChainPreset { id, name, owner },
        Some(block) => {
            let (_, layer, _, block) = found(project, block)?;
            PresetAction::SaveBlockPreset {
                id,
                name,
                owner,
                layer,
                block: block.id,
            }
        }
    }))
}

/// How much of an insert is heard, percent, as its list offers it.
const MIXES: [f64; 6] = [100.0, 75.0, 50.0, 35.0, 20.0, 10.0];

/// The list insert `id` opens, its controls `shown` in the strip or not.
#[must_use]
pub fn menu(project: &ProjectState, id: BlockId, shown: bool, picked: &[TrackId], presets: &Presets) -> Vec<Row<Ask>> {
    let Some((owner, layer, _, block)) = found(project, id) else {
        return Vec::new();
    };
    let listed = crate::fx_rows(project, owner);
    let (at, count) = (listed.iter().position(|row| row.slot == id).unwrap_or_default(), listed.len());
    let pick = |label: &str, checked: bool, action: ChainAction| Row::Pick {
        label: label.into(),
        checked,
        edit: Ask::Edit(Edit::Project(effects(owner, action))),
    };
    let moved =
        |label: &str, to: Option<usize>| match to.and_then(|to| dropped(project, id, owner, place_of(project, id, owner, to), false)) {
            Some(edit) => Row::Pick {
                label: label.into(),
                checked: false,
                edit: Ask::Edit(edit),
            },
            None => Row::Dim(label.into()),
        };
    let named = |processor: &str, name: &str| {
        let kind = BlockKind::from_processor(&PluginId::parse(processor).ok()?, name);
        let same = kind.processor() == block.kind.processor();
        let action = ChainAction::ReplaceBlock {
            layer: layer.clone(),
            block: block.id.clone(),
            kind,
            name: String::new(),
            state: None,
        };
        (!same).then(|| Row::Pick {
            label: name.into(),
            checked: false,
            edit: Ask::Edit(step(effect_keying::replaced(project, owner, &block, effects(owner, action)))),
        })
    };
    let mix = |percent: f64| {
        let action = ChainAction::SetBlockWet {
            layer: layer.clone(),
            block: block.id.clone(),
            wet: percent / 100.0,
        };
        pick(&format!("{percent:.0} %"), (block.wet * 100.0).round() == percent, action)
    };
    let mut rows = vec![
        Row::Pick {
            label: if crate::originals::of(project, id).is_some() {
                "Restore original".into()
            } else {
                "Replace with ours…".into()
            },
            checked: false,
            edit: Ask::Replace(Some(id)),
        },
        Row::Pick {
            label: "Review missing effects in song…".into(),
            checked: false,
            edit: Ask::Replace(None),
        },
        Row::Pick {
            label: "Open".into(),
            checked: false,
            edit: Ask::Open(id),
        },
        Row::Pick {
            label: "Controls in the strip".into(),
            checked: shown,
            edit: Ask::Controls(id),
        },
        pick(
            "Bypassed",
            block.bypass,
            ChainAction::BypassBlock {
                layer: layer.clone(),
                block: block.id.clone(),
                bypass: !block.bypass,
            },
        ),
        Row::Sub(format!("Mix: {:.0} %", block.wet * 100.0), MIXES.map(mix).to_vec()),
        Row::Separator,
        moved("Move up", at.checked_sub(1)),
        moved("Move down", (at + 1 < count).then_some(at + 2)),
        Row::Sub("Copy to".into(), copy_rows(project, owner, &[id], picked)),
        Row::Sub(
            "Replace with".into(),
            folded(OFFERED.iter().filter_map(|(id, name)| named(id, name)).collect(), MOST),
        ),
        browse("Browse for another…", crate::placement::Place::Over(id)),
        browse("Browse to add before…", crate::placement::Place::Before(id)),
        Row::Separator,
        Row::Sub("Presets".into(), block_presets(owner, &layer, &block, presets)),
        Row::Pick {
            label: "Save preset".into(),
            checked: false,
            edit: Ask::NamePreset(Some(id)),
        },
        Row::Separator,
        Row::Pick {
            label: "Remove".into(),
            checked: false,
            edit: Ask::Edit(step(removed(project, owner, &[(layer.clone(), block.clone())]))),
        },
    ];
    let mix = rows.iter().position(|row| matches!(row, Row::Separator)).unwrap_or(rows.len());
    rows.splice(mix..mix, crate::keying::rows(project, owner, &block));
    rows.retain(|row| !matches!(row, Row::Sub(_, inside) if inside.is_empty()));
    rows
}

/// The list the effects button opens: the whole chain's.
#[must_use]
pub fn chain_menu(project: &ProjectState, owner: Owner, picked: &[TrackId], presets: &Presets) -> Vec<Row<Ask>> {
    let chain = project.effects.chain(owner);
    let blocks: Vec<(String, Block)> = chain
        .iter()
        .flat_map(|chain| &chain.lanes)
        .flat_map(|layer| layer.blocks.iter().map(|block| (layer.name.clone(), block.clone())))
        .collect();
    let mut rows = vec![Row::Sub("Add".into(), add_menu(project, owner, presets))];
    let kept = crate::originals::menu(project, owner);
    if !kept.is_empty() {
        rows.push(Row::Sub("Originals".into(), kept));
    }
    rows.push(Row::Pick {
        label: "Review missing effects in song…".into(),
        checked: false,
        edit: Ask::Replace(None),
    });
    if let Owner::Track(track) = owner {
        rows.push(Row::Pick {
            label: "EQ and level to the master…".into(),
            checked: false,
            edit: Ask::TraceSound(track),
        });
    }
    if blocks.is_empty() {
        return rows;
    }
    // Keep individual bypass states intact across a whole-chain audition.
    let bypass = !chain.is_some_and(|chain| chain.bypass);
    rows.push(Row::Pick {
        label: "Compare and performance…".into(),
        checked: false,
        edit: Ask::CompareInserts(owner),
    });
    let whole: Vec<BlockId> = blocks.iter().filter_map(|(_, block)| block.id.parse().ok().map(BlockId)).collect();
    let pick = |label: &str, checked: bool, edit: Edit| Row::Pick {
        label: label.into(),
        checked,
        edit: Ask::Edit(edit),
    };
    rows.extend([
        pick(
            "All bypassed",
            !bypass,
            Edit::Project(effects(owner, ChainAction::BypassChain { bypass })),
        ),
        Row::Sub("Copy all to".into(), copy_rows(project, owner, &whole, picked)),
        Row::Separator,
        Row::Pick {
            label: "Save chain preset".into(),
            checked: false,
            edit: Ask::NamePreset(None),
        },
        Row::Separator,
        pick("Remove all", false, Edit::Together(removed(project, owner, &blocks))),
    ]);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::Track;

    const KICK: Owner = Owner::Track(TrackId(1));
    const SNARE: Owner = Owner::Track(TrackId(2));

    fn done(project: &ProjectState, edit: Option<Edit>) -> ProjectState {
        match edit.expect("an edit") {
            Edit::Project(action) => project.apply(&action).expect("allowed"),
            Edit::Together(actions) => project.apply_all(&actions).expect("allowed"),
            other => panic!("not the project's: {other:?}"),
        }
    }

    /// The kick through an EQ and a compressor; the snare through nothing.
    fn song() -> ProjectState {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Kick"), Track::new(TrackId(2), "Snare")], []);
        let song = done(&song, add(&song, KICK, "fts:eq").map(|(_, edit)| edit));
        done(&song, add(&song, KICK, "fts:comp").map(|(_, edit)| edit))
    }

    #[test]
    fn a_plug_ins_row_is_its_own_name_not_its_format_or_maker() {
        let names = [
            "VST3: Comp 3 (Maker)",
            "CLAP: Verb",
            "VSTi: Keys (Maker) (32 out)",
            "Vocal: Air (wide)",
            "EQ",
        ];
        assert_eq!(names.map(product), ["Comp 3", "Verb", "Keys", "Vocal: Air (wide)", "EQ"]);
    }

    #[test]
    fn a_block_given_its_effects_former_name_has_its_name() {
        let named = |processor: &str, name: &str| {
            let kind = BlockKind::from_processor(&PluginId::parse(processor).expect("an id"), "");
            block_name(&Block {
                name: name.into(),
                ..Block::new("1", kind)
            })
        };
        assert_eq!(named("fts:mic-modeling", "Mic modelling"), "Microphone");
        assert_eq!(named("fts:mic-modeling", ""), "Microphone");
        assert_eq!(named("fts:mic-modeling", "Room"), "Room", "a name someone gave it");
        assert_eq!(named("fts:eq", "Mic modelling"), "Mic modelling");
        for (processor, before) in FORMERLY {
            assert_eq!(named(processor, before), effect_name(processor));
        }
    }

    /// A strip's count opens its effects by their names, ticked while on; a
    /// track's print is said there, and on the strip while it plays.
    #[test]
    fn a_strips_count_lists_its_effects_and_its_print() {
        let song = song();
        let first = crate::fx_rows(&song, KICK)[0].slot;
        let song = done(&song, toggle_bypass(&song, first));
        let rows = |song: &ProjectState| -> Vec<(String, bool)> {
            let rows = effects_menu(song, KICK).into_iter();
            rows.map(|row| match row {
                Row::Pick {
                    label,
                    checked,
                    edit: Ask::Open(_),
                } => (label, checked),
                Row::Dim(label) => (label, false),
                Row::Separator => ("—".into(), false),
                other => panic!("{other:?}"),
            })
            .collect()
        };
        let named = |names: &[(&str, bool)]| -> Vec<(String, bool)> { names.iter().map(|(name, on)| ((*name).into(), *on)).collect() };
        assert_eq!(rows(&song), named(&[("EQ", false), ("Compressor", true)]));
        assert_eq!(Print::of(&song, KICK), None);

        let mut print = item::Item::new(item::ItemId(1), TrackId(1), "audio", 0.0, 4.0);
        print.data.insert("freeze_post_fx".into(), item::KindValue::Flag(true));
        let with = |print: &item::Item| {
            song.apply(&item::ItemAction::AddItem { item: print.clone() }.into())
                .expect("allowed")
        };
        assert_eq!(Print::of(&with(&print), KICK), Some(Print::Playing));
        print.data.insert("print_stale".into(), item::KindValue::Flag(true));
        assert_eq!(Print::of(&with(&print), KICK), Some(Print::Old));
        print.muted = true;
        assert_eq!(
            rows(&with(&print)),
            named(&[("EQ", false), ("Compressor", true), ("—", false), ("Print off", false)])
        );
    }

    /// An effect deleted that a kept mix has settings for leaves its number
    /// to nothing: the next one added isn't taken for it.
    #[test]
    fn a_deleted_effects_number_kept_in_a_mix_isnt_given_again() {
        use project::ProjectAction;
        let song = song();
        let keep = mix_snapshot::SnapshotAction::TakeSnapshot {
            id: mix_snapshot::SnapshotId(1),
            name: "Mix 1".into(),
            scope: None,
            only: None,
            parent: None,
        };
        let kept = song.apply(&ProjectAction::Snapshot(keep)).expect("kept");
        let delete = ChainAction::RemoveBlock {
            layer: MAIN.into(),
            block: "2".into(),
        };
        let without = kept.apply(&effects(KICK, delete)).expect("deleted");
        let (id, edit) = add(&without, SNARE, "fts:comp").expect("offered");
        assert_eq!(id, BlockId(3));
        assert!(done(&without, Some(edit)).effects.block(3).is_some());
    }

    fn on(project: &ProjectState, owner: Owner) -> Vec<String> {
        crate::fx_rows(project, owner).into_iter().map(|row| row.name).collect()
    }

    fn pick(rows: &[Row<Ask>], named: &str) -> Ask {
        fn all(rows: &[Row<Ask>]) -> Vec<&Row<Ask>> {
            rows.iter()
                .flat_map(|row| if let Row::Sub(_, inside) = row { all(inside) } else { vec![row] })
                .collect()
        }
        let row = all(rows).into_iter().find_map(|row| match row {
            Row::Pick { label, edit, .. } if label == named => Some(edit.clone()),
            _ => None,
        });
        row.unwrap_or_else(|| panic!("no {named} in {rows:?}"))
    }

    fn edit(song: &ProjectState, ask: Ask) -> Option<Edit> {
        match ask {
            Ask::Edit(edit) | Ask::Added(_, edit) => Some(edit),
            Ask::Copy { blocks, onto } => Some(copied(song, &blocks, &onto)),
            _ => None,
        }
    }

    #[test]
    fn every_effect_offered_can_be_added_and_reads_by_its_name() {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Kick")], []);
        for (id, name) in OFFERED.into_iter().chain(NOTE_EFFECTS) {
            assert_eq!(
                on(
                    &done(&song, edit(&song, pick(&add_menu(&song, KICK, &Presets::default()), name))),
                    KICK
                ),
                [name],
                "{id}"
            );
        }
    }

    #[test]
    fn a_row_is_dragged_to_another_place_and_another_strip() {
        let song = song();
        let below = done(&song, dropped(&song, BlockId(1), KICK, 2, false));
        assert_eq!(on(&below, KICK), ["Compressor", "EQ"]);
        assert_eq!(
            (
                dropped(&song, BlockId(1), KICK, 0, false),
                dropped(&song, BlockId(1), KICK, 1, false)
            ),
            (None, None),
            "let go where it is"
        );
        let over = done(&song, dropped(&song, BlockId(2), SNARE, 0, false));
        assert_eq!(
            (on(&over, KICK), on(&over, SNARE)),
            (vec!["EQ".to_owned()], vec!["Compressor".to_owned()])
        );
        let copy = done(&song, dropped(&song, BlockId(2), SNARE, 0, true));
        assert_eq!((on(&copy, KICK).len(), on(&copy, SNARE)), (2, vec!["Compressor".to_owned()]));
    }

    /// The song with the compressor's first knob drawn, two automation items
    /// of one curve on it, and its bypass drawn too.
    fn ridden() -> ProjectState {
        let on = |id: u64, index: u32, points: Vec<curve::Point>| AutomationAction::AddEnvelope {
            envelope: Envelope {
                points,
                ..Envelope::new(EnvelopeId(id), Address::new(Holder::Slot(2), index))
            },
        };
        let pool = Pool {
            id: PoolId(4),
            length: 1.0,
            points: vec![curve::Point::new(0.0, 0.2), curve::Point::new(1.0, 0.9)],
        };
        let item = |id: u64, at: f64| AutomationItemAction::AddAutomationItem {
            item: AutomationItem::new(AutomationItemId(id), EnvelopeId(7), PoolId(4), at, 1.0),
        };
        song()
            .apply_all(&[
                on(7, 0, vec![curve::Point::new(0.0, 0.5), curve::Point::new(8.0, 0.75)]).into(),
                on(8, automation::SLOT_BYPASS, vec![curve::Point::new(2.0, 1.0)]).into(),
                AutomationItemAction::AddPool { pool }.into(),
                item(1, 2.0).into(),
                item(2, 4.0).into(),
            ])
            .expect("allowed")
    }

    /// Automation items: where each is, and its curve.
    type Placed = Vec<(f64, Vec<curve::Point>)>;

    /// What block `id`'s envelopes are, their numbers aside: the parameter,
    /// the points, and each automation item's place and curve.
    fn rides(project: &ProjectState, id: u64) -> Vec<(parameters::ParameterId, Vec<curve::Point>, Placed)> {
        let items = &project.automation_items;
        let on = project.automation.envelopes().iter();
        on.filter(|each| each.target.holder == Holder::Slot(id))
            .map(|each| {
                let placed = items.on(each.id);
                let placed = placed.map(|item| (item.at, items.pool(item.pool).expect("its curve").points.clone()));
                (each.target.parameter.clone(), each.points.clone(), placed.collect())
            })
            .collect()
    }

    #[test]
    fn a_moved_effect_keeps_its_automation() {
        let song = ridden();
        let over = done(&song, dropped(&song, BlockId(2), SNARE, 0, false));
        assert_eq!(over.effects.block(2).unwrap().0, SNARE);
        assert_eq!(rides(&over, 2), rides(&song, 2));
    }

    #[test]
    fn a_copied_effect_keeps_its_automation() {
        let song = ridden();
        let drawn = rides(&song, 2);
        assert_eq!((drawn.len(), drawn[0].2.len()), (2, 2));
        // Dragged with Alt: the copy is block 3.
        let dragged = done(&song, dropped(&song, BlockId(2), SNARE, 0, true));
        assert_eq!((rides(&dragged, 3), rides(&dragged, 2)), (drawn.clone(), drawn.clone()));
        // The whole chain, by its list: 3 is the EQ, 4 the compressor.
        let rows = chain_menu(&song, KICK, &[], &Presets::default());
        let all = done(&song, edit(&song, pick(&rows, "Snare")));
        assert_eq!((rides(&all, 3), rides(&all, 4)), (Vec::new(), drawn.clone()));
        // To two strips at once, each copy's its own.
        let two = done(&song, Some(copied(&song, &[BlockId(2)], &[KICK, SNARE])));
        assert_eq!((rides(&two, 3), rides(&two, 4)), (drawn.clone(), drawn.clone()));
        // The two items still share a curve, and it isn't the first's.
        let pools: Vec<u64> = all.automation_items.pools().iter().map(|pool| pool.id.0).collect();
        assert_eq!(pools, [4, 5]);
        let flat = AutomationItemAction::SetPoolPoints {
            pool: PoolId(5),
            points: vec![curve::Point::new(0.0, 0.0)],
        };
        assert_eq!(rides(&all.apply(&flat.into()).expect("allowed"), 2), drawn);
    }

    #[test]
    fn an_inserts_list_does_what_it_says() {
        let song = song();
        let rows = menu(&song, BlockId(2), false, &[TrackId(1), TrackId(2)], &Presets::default());
        let after = |named: &str| done(&song, edit(&song, pick(&rows, named)));
        assert_eq!(on(&after("Move up"), KICK), ["Compressor", "EQ"]);
        assert!(rows.contains(&Row::Dim("Move down".into())), "it's the last");
        assert_eq!(on(&after("The selected track"), SNARE), ["Compressor"]);
        assert_eq!(on(&after("Saturation"), KICK), ["EQ", "Saturation"]);
        assert_eq!(on(&after("Remove"), KICK), ["EQ"]);
        assert!(!crate::fx_rows(&after("Bypassed"), KICK)[1].enabled);
        assert_eq!(after("50 %").effects.block(2).expect("there").2.wet, 0.5);
        assert_eq!(pick(&rows, "Save preset"), Ask::NamePreset(Some(BlockId(2))));
    }

    #[test]
    fn a_whole_chain_is_bypassed_copied_and_cleared_in_one_step() {
        let song = song();
        let rows = chain_menu(&song, KICK, &[], &Presets::default());
        let after = |named: &str| done(&song, edit(&song, pick(&rows, named)));
        let mixed = done(&song, toggle_bypass(&song, BlockId(2)));
        let toggle = |song: &ProjectState| {
            done(
                song,
                edit(song, pick(&chain_menu(song, KICK, &[], &Presets::default()), "All bypassed")),
            )
        };
        assert_eq!(toggle(&toggle(&mixed)).effects, mixed.effects);
        let off = after("All bypassed");
        assert!(crate::fx_rows(&off, KICK).iter().all(|row| !row.enabled));
        let back = done(
            &off,
            edit(&off, pick(&chain_menu(&off, KICK, &[], &Presets::default()), "All bypassed")),
        );
        assert!(crate::fx_rows(&back, KICK).iter().all(|row| row.enabled));
        assert_eq!(on(&after("Snare"), SNARE), ["EQ", "Compressor"]);
        assert!(on(&after("Remove all"), KICK).is_empty());
    }

    #[test]
    fn a_preset_is_saved_by_name_and_offered_to_its_own_effect() {
        let song = song();
        assert_eq!(save(&song, KICK, Some(BlockId(1)), "  ", &Presets::default()), None);
        let Some(Edit::Preset(PresetAction::SaveBlockPreset { id, name, .. })) =
            save(&song, KICK, Some(BlockId(1)), "Kick cut!", &Presets::default())
        else {
            panic!("saved")
        };
        assert_eq!((id.0.as_str(), name.as_str()), ("block-kick-cut", "Kick cut!"));
        let block = song.effects.block(1).expect("there").2.clone();
        let kept = Presets {
            blocks: vec![signal::BlockPreset {
                id: id.clone(),
                name,
                block,
            }],
            ..Presets::default()
        };
        let Some(Edit::Preset(PresetAction::SaveBlockPreset { id: second, .. })) = save(&song, KICK, Some(BlockId(1)), "kick cut", &kept)
        else {
            panic!("saved")
        };
        assert_eq!(second.0, "block-kick-cut-2", "never over another");
        assert!(
            matches!(edit(&song, pick(&menu(&song, BlockId(1), false, &[], &kept), "Kick cut!")), Some(Edit::Preset(PresetAction::LoadBlockPreset { id: loaded, .. })) if loaded == id)
        );
        assert!(
            menu(&song, BlockId(2), false, &[], &kept)
                .iter()
                .any(|row| matches!(row, Row::Sub(label, inside) if label == "Presets" && inside == &[Row::Dim("None saved".into())]))
        );
    }
}
