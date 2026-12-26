//! What hangs on an item and goes with every item made of it: its
//! envelopes, its effects, and which of its takes plays. An item added has
//! none of these; one split off has all but the effects and their envelopes.

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use automation::{
    AutomationAction, AutomationItemAction, AutomationItemId, Envelope, EnvelopeId, EnvelopeTime, PoolId, Span, edits::pin_edges,
};
use comping::{Choice, CompingAction};
use effect_chains::{EffectsAction, owner_name};
use item::{Item, ItemId};
use parameters::Holder;
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use signal::{Chain, ChainAction};

use crate::carried::on_item;

/// Which item another was made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Origin {
    pub from: ItemId,
    /// How far into it the other starts, in seconds of the timeline.
    pub starts: f64,
    /// Whether it was added: one that was split off has the takes already.
    pub added: bool,
}

/// The next ids nothing in the project has.
struct Fresh {
    envelope: u64,
    pool: u64,
    placed: u64,
    block: u64,
}

impl Fresh {
    fn new(project: &ProjectState) -> Fresh {
        let envelopes = project.automation.envelopes().iter().map(|envelope| envelope.id.0);
        let blocks = project.effects.chains().iter().flat_map(|owned| {
            let layers = owned.chain.lanes.iter();
            layers.flat_map(|layer| layer.blocks.iter().filter_map(|block| block.id.parse::<u64>().ok()))
        });
        Fresh {
            pool: project.automation_items.pools().iter().map(|pool| pool.id.0).max().unwrap_or(0),
            placed: project.automation_items.items().iter().map(|item| item.id.0).max().unwrap_or(0),
            envelope: envelopes.max().unwrap_or(0) + 1,
            block: blocks.max().unwrap_or(0) + 1,
        }
    }

    fn envelope(&mut self) -> EnvelopeId {
        self.envelope += 1;
        EnvelopeId(self.envelope - 1)
    }

    fn block(&mut self) -> u64 {
        self.block += 1;
        self.block - 1
    }
}

/// What the whole copies of items get of what hangs on them: `made` are the
/// copies, each with the item it is one of.
#[must_use]
pub fn hangs_on(project: &ProjectState, made: &[(Item, ItemId)]) -> Vec<ProjectAction> {
    let whole = |(item, from): &(Item, ItemId)| {
        let origin = Origin {
            from: *from,
            starts: 0.0,
            added: true,
        };
        (item.clone(), origin)
    };
    let made: Vec<(Item, Origin)> = made.iter().map(whole).collect();
    copies(project, project, &made)
}

/// What each of `made` gets of what hangs on the item it was made of, as
/// that stands in `source`, with ids new to `project`.
pub(crate) fn copies(project: &ProjectState, source: &ProjectState, made: &[(Item, Origin)]) -> Vec<ProjectAction> {
    let envelopes = on_items(source);
    let mut fresh = Fresh::new(project);
    let mut out = Vec::new();
    for (item, origin) in made {
        if origin.added {
            out.extend(takes(source, origin.from, item.id));
        }
        let owner = effect_chains::Owner::Item(item.id);
        let mut blocks = BTreeMap::new();
        if let Some(chain) = source.effects.chain(effect_chains::Owner::Item(origin.from)) {
            let (chain, renumbered) = renumbered(chain, origin.from, item.id, &mut fresh);
            blocks = renumbered;
            let action = ChainAction::ReplaceChain { chain };
            out.push(EffectsAction { owner, action }.into());
        }
        let original = source.items.get(origin.from).map_or(0.0, |from| from.length);
        let is_whole = origin.starts == 0.0 && item.length >= original;
        let mut pools = BTreeMap::new();
        for envelope in &envelopes {
            // A split takes the item's own rides along; not its effects'.
            if !origin.added && !matches!(envelope.target.holder, Holder::Slot(_)) {
                continue;
            }
            let Some(holder) = moved(envelope.target.holder, origin.from, item, &blocks) else {
                continue;
            };
            let counted = |at| match envelope.time {
                EnvelopeTime::Seconds => at,
                EnvelopeTime::Beats => source.tempo.beats_at(time::Seconds(at)).0,
            };
            let span = Span {
                from: counted(origin.starts),
                to: counted(origin.starts + item.length),
            };
            let id = fresh.envelope();
            let mut ride = if is_whole { (*envelope).clone() } else { cropped(envelope, span) };
            ride.id = id;
            ride.target.holder = holder;
            out.push(AutomationAction::AddEnvelope { envelope: ride }.into());

            // Keep links inside one copy, with curves independent of the source.
            for placed in source.automation_items.on(envelope.id) {
                let mut copy = *placed;
                if !is_whole {
                    let start = placed.at.max(span.from);
                    let end = (placed.at + placed.length).min(span.to);
                    if end <= start {
                        continue;
                    }
                    copy.at = start - span.from;
                    copy.length = end - start;
                    copy.offset += (start - placed.at) * placed.rate;
                }
                let Some(pool) = source.automation_items.pool(placed.pool) else {
                    continue;
                };
                copy.pool = *pools.entry(pool.id).or_insert_with(|| {
                    fresh.pool += 1;
                    let mut pool = pool.clone();
                    pool.id = PoolId(fresh.pool);
                    let id = pool.id;
                    out.push(AutomationItemAction::AddPool { pool }.into());
                    id
                });
                fresh.placed += 1;
                copy.id = AutomationItemId(fresh.placed);
                copy.envelope = id;
                out.push(AutomationItemAction::AddAutomationItem { item: copy }.into());
            }
        }
    }
    out
}

/// Keep the identities and authors of the points between the pinned edges.
fn cropped(envelope: &Envelope, span: Span) -> Envelope {
    let mut ride = pin_edges(envelope, span);
    let inside = ride.identified().filter(|(_, point)| (span.from..=span.to).contains(&point.at));
    let (ids, points) = inside
        .map(|(id, point)| {
            let mut point = *point;
            point.at -= span.from;
            (id, point)
        })
        .unzip();
    ride.point_ids = ids;
    ride.points = points;
    ride.authors.retain(|id, _| ride.point_ids.contains(id));
    ride
}

/// The envelopes on items, their takes and their effects.
fn on_items(project: &ProjectState) -> Vec<&Envelope> {
    let envelopes = project.automation.envelopes().iter();
    envelopes
        .filter(|envelope| match envelope.target.holder {
            Holder::Item(_) | Holder::Take { .. } => true,
            Holder::Slot(block) => on_item(project, block),
            _ => false,
        })
        .collect()
}

/// What holds on `item` the parameter that `holder` holds on `from`; none
/// when it isn't one of `from`'s.
fn moved(holder: Holder, from: ItemId, item: &Item, blocks: &BTreeMap<u64, u64>) -> Option<Holder> {
    match holder {
        Holder::Item(id) if id == from.0 => Some(Holder::Item(item.id.0)),
        Holder::Take { item: id, lane } if id == from.0 && item.takes.iter().any(|take| take.lane.0 == lane) => {
            Some(Holder::Take { item: item.id.0, lane })
        }
        Holder::Slot(block) => blocks.get(&block).map(|block| Holder::Slot(*block)),
        _ => None,
    }
}

/// `chain` for `to`, each effect with a number of its own (a number is one
/// effect's in the whole project), and which became which.
fn renumbered(chain: &Chain, from: ItemId, to: ItemId, fresh: &mut Fresh) -> (Chain, BTreeMap<u64, u64>) {
    let mut chain = chain.clone();
    let mut numbers = BTreeMap::new();
    if chain.name == owner_name(effect_chains::Owner::Item(from)) {
        chain.name = owner_name(effect_chains::Owner::Item(to));
    }
    for block in chain.lanes.iter_mut().flat_map(|layer| layer.blocks.iter_mut()) {
        let new = fresh.block();
        if let Ok(was) = block.id.parse::<u64>() {
            numbers.insert(was, new);
        }
        block.id = new.to_string();
    }
    for target in chain.macros.iter_mut().flat_map(|knob| knob.targets.iter_mut()) {
        let new: Option<String> = target
            .block
            .parse()
            .ok()
            .and_then(|was: u64| numbers.get(&was))
            .map(ToString::to_string);
        if let Some(new) = new {
            target.block = new;
        }
    }
    for port in chain
        .lanes
        .iter_mut()
        .flat_map(|layer| layer.sends.iter_mut())
        .filter_map(|send| send.port.as_mut())
    {
        let new = port.block.parse().ok().and_then(|was: u64| numbers.get(&was));
        if let Some(new) = new {
            port.block = new.to_string();
        }
    }
    (chain, numbers)
}

/// The takes' lanes, comps and choice of `from`, made on `to`.
fn takes(project: &ProjectState, from: ItemId, to: ItemId) -> Vec<ProjectAction> {
    let Some(comping) = project.compings.get(Owner::Item(from)) else {
        return Vec::new();
    };
    let lanes = comping.lanes().iter().map(|lane| CompingAction::AddLane {
        lane: lane.clone(),
        at: None,
    });
    let record = comping.record_lane().map(|lane| CompingAction::SetRecordLane { lane: Some(lane) });
    let comps = comping.comps().iter().flat_map(|comp| {
        let areas = comp.areas.iter().map(move |area| CompingAction::AddCompArea {
            comp: comp.id,
            area: *area,
        });
        let made = CompingAction::CreateComp {
            id: comp.id,
            name: comp.name.clone(),
        };
        core::iter::once(made).chain(areas)
    });
    let choice = match comping.choice() {
        Some(Choice::Lane(lane)) => CompingAction::PlayLane { lane },
        Some(Choice::Comp(id)) => CompingAction::SetActiveComp { id: Some(id) },
        None => CompingAction::SetActiveComp { id: None },
    };
    let owner = Owner::Item(to);
    lanes
        .chain(record)
        .chain(comps)
        .chain(core::iter::once(choice))
        .map(|action| LaneAction { owner, action }.into())
        .collect()
}
