//! Mix transfer is a plan of ordinary undoable actions. Track numbers
//! identify rows only within their own song. Even an exact match is shown.
use effect_chains::{EffectsAction, Owner};
use mix_snapshot::{Category, Change, capture, recall};
use project::{ProjectAction, ProjectState};
use routing::Destination;
use std::collections::{BTreeMap, BTreeSet};
use track::TrackId;

pub const PARTS: [&str; 7] = ["Levels", "Pan and width", "Mute and solo", "Polarity", "Sends", "Effects", "Master"];
pub type Mapping = BTreeMap<TrackId, TrackId>;

pub fn label(song: &ProjectState, id: TrackId) -> String {
    let mut path = Vec::new();
    let mut at = song.tracks.get(id);
    while let Some(track) = at {
        path.push(track.name.trim());
        at = track.parent.and_then(|p| song.tracks.get(p));
    }
    path.reverse();
    path.join(" / ")
}

/// Unique full paths first, then unique leaf names. Never use row order.
pub fn suggest(source: &ProjectState, target: &ProjectState) -> Mapping {
    let mut mapping = Mapping::new();
    for full in [true, false] {
        let index = |song: &ProjectState| {
            let mut names = BTreeMap::new();
            for track in song.tracks.all() {
                if track.name.trim().is_empty() {
                    continue;
                }
                let key = if full { label(song, track.id) } else { track.name.trim().into() };
                names.entry(key.to_lowercase()).or_insert_with(Vec::new).push(track.id);
            }
            names
        };
        let destinations = index(target);
        for (key, from) in index(source) {
            if let ([a], Some([b])) = (from.as_slice(), destinations.get(&key).map(Vec::as_slice))
                && !mapping.values().any(|v| v == b)
            {
                mapping.entry(*a).or_insert(*b);
            }
        }
    }
    mapping
}

#[derive(Default, Clone, PartialEq)]
pub struct Plan {
    pub actions: Vec<ProjectAction>,
    pub notices: Vec<String>,
}

/// `chain` with numbers of the song it goes into; `all` gets which became
/// which.
fn fresh_chain(
    chain: &mut signal::Chain,
    current: Option<&signal::Chain>,
    next: &mut u64,
    all: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let mut ids = BTreeMap::new();
    for lane in &mut chain.lanes {
        let previous = current.and_then(|c| c.lanes.iter().find(|old| old.name == lane.name));
        for (i, block) in lane.blocks.iter_mut().enumerate() {
            let id = if let Some(old) = previous
                .and_then(|l| l.blocks.get(i))
                .filter(|b| b.kind.processor() == block.kind.processor())
            {
                old.id.clone()
            } else {
                let fresh = next.to_string();
                *next = next.checked_add(1).ok_or("No free effect number")?;
                fresh
            };
            ids.insert((lane.name.clone(), std::mem::replace(&mut block.id, id.clone())), id);
        }
        for block in &mut lane.blocks {
            if let Some(previous) = &mut block.replaces {
                let fresh = ids.get(&(lane.name.clone(), previous.clone())).ok_or("Missing original effect")?;
                previous.clone_from(fresh);
            }
        }
        for port in lane.sends.iter_mut().filter_map(|send| send.port.as_mut()) {
            if let Some(id) = ids.get(&(lane.name.clone(), port.block.clone())) {
                port.block.clone_from(id);
            }
        }
    }
    all.extend(ids.into_iter().map(|((_, was), id)| (was, id)));
    Ok(())
}

fn chains(source: &ProjectState, target: &ProjectState, map: &Mapping, master: bool, plan: &mut Plan) -> Result<(), String> {
    let tracks = map
        .iter()
        .flat_map(|(&a, &b)| [(Owner::Track(a), Owner::Track(b)), (Owner::Input(a), Owner::Input(b))]);
    let mut next = target.next_block();
    let pairs: Vec<(Owner, Owner)> = tracks.chain(master.then_some((Owner::Master, Owner::Master))).collect();
    let mut ids = BTreeMap::new();
    let mut made = Vec::new();
    for &(from, owner) in &pairs {
        let incoming = source.effects.chain(from);
        let current = target.effects.chain(owner);
        if incoming == current {
            let same = incoming.iter().flat_map(|chain| &chain.lanes).flat_map(|lane| &lane.blocks);
            ids.extend(same.map(|block| (block.id.clone(), block.id.clone())));
            continue;
        }
        let mut chain = incoming.cloned().unwrap_or_else(|| effect_chains::new_chain(owner));
        chain.name = current.map_or_else(|| effect_chains::owner_name(owner), |c| c.name.clone());
        if let Some(was) = current {
            chain.inputs = chain.inputs.max(was.inputs);
            chain.outputs = chain.outputs.max(was.outputs);
        }
        fresh_chain(&mut chain, current, &mut next, &mut ids)?;
        made.push((owner, chain));
    }
    let goes = |on: signal::Owner| {
        pairs
            .iter()
            .find(|(from, _)| signal::Owner::from(*from) == on)
            .map(|(_, to)| (*to).into())
    };
    for (owner, mut chain) in made {
        // A macro that moves other tracks moves the ones they went onto; one
        // that didn't come along is some other track here.
        chain
            .retarget_outside(|moved| moved.on.is_none_or(|on| goes(on).is_some()) && (moved.is_strip() || ids.contains_key(&moved.block)));
        chain.follow_copies(|id| ids.get(id).cloned(), goes);
        let current = target.effects.chain(owner);
        if current == Some(&chain) {
            continue;
        }
        let names = |c: &signal::Chain| {
            c.lanes
                .iter()
                .flat_map(|l| &l.blocks)
                .map(crate::inserts::block_name)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let old = current.map(names).unwrap_or_default();
        let new = names(&chain);
        if !old.is_empty() || !new.is_empty() {
            plan.notices
                .push(format!("{} · [{}] → [{}]", effect_chains::owner_name(owner), old, new));
        }

        plan.actions.push(
            EffectsAction {
                owner,
                action: signal::ChainAction::ReplaceChain { chain },
            }
            .into(),
        );
    }
    Ok(())
}

/// Preflight every change against the destination. No song is modified.
pub fn preview(source: &ProjectState, target: &ProjectState, map: &Mapping, parts: &[bool; 7]) -> Result<Plan, String> {
    let [levels, pan, mute, polarity, sends, fx, master] = *parts;
    let mut used = BTreeSet::new();
    for (&a, &b) in map {
        if source.tracks.get(a).is_none() || target.tracks.get(b).is_none() {
            return Err(format!("Unknown track #{} → #{}", a.0, b.0));
        }
        if !used.insert(b) {
            return Err(format!("More than one source for #{}", b.0));
        }
    }
    let mut plan = Plan::default();
    let mut only = BTreeSet::new();
    if levels {
        only.insert(Category::Volume);
    }
    if pan {
        only.extend([Category::Pan, Category::Width]);
    }
    if mute {
        only.extend([Category::Mute, Category::Solo]);
    }
    if polarity {
        only.insert(Category::Polarity);
    }
    if sends {
        only.insert(Category::Sends);
    }
    if !only.is_empty() {
        let mut snap = capture(String::new(), None, Some(&only), source.mix());
        if !master {
            snap.master = None;
        }
        snap.strips = snap.strips.into_iter().filter_map(|(id, s)| Some((*map.get(&id)?, s))).collect();
        if sends {
            let mut next = crate::sends::fresh(target);
            let mut keep = BTreeSet::new();
            for route in &mut snap.sends {
                let Some(&from) = map.get(&route.from) else { continue };
                if let Destination::Track { track, .. } = &mut route.to {
                    let Some(&to) = map.get(track) else {
                        keep.insert(from);
                        plan.notices.push(format!(
                            "Keep routes on #{} · missing destination {} #{}",
                            from.0,
                            label(source, *track),
                            track.0
                        ));
                        continue;
                    };
                    *track = to;
                }
            }
            let mut routes = Vec::new();
            for mut route in snap.sends {
                let Some(&from) = map.get(&route.from) else { continue };
                if keep.contains(&from) {
                    continue;
                }
                route.from = from;
                let same = target
                    .routing
                    .sends_from(from)
                    .find(|s| s.to == route.to && !routes.iter().any(|r: &routing::Send| r.id == s.id));
                if let Some(existing) = same {
                    route.id = existing.id;
                } else {
                    route.id = next;
                    next.0 = next.0.checked_add(1).ok_or("No free send number")?;
                }
                if same != Some(&route) {
                    let destination = match route.to {
                        Destination::Track { track, channels } => format!(
                            "{} #{} · channels {}–{}",
                            label(target, track),
                            track.0,
                            channels.start + 1,
                            channels.start + channels.count
                        ),
                        Destination::Hardware { outputs } => format!("Hardware {}–{}", outputs.start + 1, outputs.start + outputs.count),
                    };
                    plan.notices.push(format!("#{} → {destination} · {:?}", from.0, route.tap));
                }
                routes.push(route);
            }
            snap.sends = routes;
            snap.parents_off = Some(
                source
                    .routing
                    .parent_send_off()
                    .iter()
                    .filter_map(|id| map.get(id).copied())
                    .collect(),
            );
            // A partially mapped bus must not lose its existing feed.
            if !keep.is_empty() {
                snap.sends
                    .extend(target.routing.sends().iter().filter(|s| keep.contains(&s.from)).cloned());
                if let Some(off) = &mut snap.parents_off {
                    for id in keep {
                        off.remove(&id);
                        if !target.routing.parent_send(id) {
                            off.insert(id);
                        }
                    }
                }
            }
        }
        let result = recall(&snap, None, target.mix());
        if !result.missing.is_empty() {
            return Err(format!("Missing {:?}", result.missing));
        }
        plan.actions.extend(result.changes.into_iter().map(|c| match c {
            Change::Mixer(m) => m.into(),
            Change::Routing(r) => r.into(),
            Change::Effects(e) => e.into(),
        }));
    }
    if fx {
        chains(source, target, map, master, &mut plan)?;
    }
    for action in &plan.actions {
        if let ProjectAction::Routing(r) = action {
            match r {
                routing::RoutingAction::RemoveSend { id } => plan.notices.push(format!(
                    "Remove send #{} on track #{}",
                    id.0,
                    target.routing.send(*id).unwrap().from.0
                )),
                routing::RoutingAction::SetParentSend { track, on } => {
                    plan.notices
                        .push(format!("#{} · parent output {}", track.0, if *on { "on" } else { "off" }))
                }
                _ => {}
            }
        }
    }
    let after = target.apply_all(&plan.actions).map_err(|e| e.to_string())?;
    for envelope in target.automation.envelopes() {
        if target.has_target(&envelope.target) && (!after.has_target(&envelope.target) || after.automation.get(envelope.id).is_none()) {
            return Err(format!(
                "Would remove automation on {:?}. Deselect Effects or Sends, or skip that track.",
                envelope.target.holder
            ));
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mixer::MixerAction;
    use routing::{RoutingAction, Send, SendId};
    use track::Track;

    fn song(offset: u64) -> ProjectState {
        let t = |n, name: &str| Track::new(TrackId(n + offset), name);
        ProjectState::from_parts([t(1, "Bass"), t(2, "Bus"), t(3, "L"), t(4, "L")], [])
    }

    #[test]
    fn transfer_ambiguous_names_need_a_choice_and_duplicates_are_refused() {
        let (a, b) = (song(0), song(10));
        let mut map = suggest(&a, &b);
        assert_eq!(map.len(), 2);
        assert_eq!(map[&TrackId(1)], TrackId(11));
        map.insert(TrackId(3), TrackId(11));
        assert!(preview(&a, &b, &map, &[true; 7]).is_err());
        map.insert(TrackId(3), TrackId(14));
        assert!(preview(&a, &b, &map, &[true; 7]).is_ok());
    }

    fn with_send(p: ProjectState, from: u64, to: u64) -> ProjectState {
        p.apply(
            &RoutingAction::AddSend {
                send: Send::to_track(SendId(1), TrackId(from), TrackId(to)),
            }
            .into(),
        )
        .unwrap()
    }

    #[test]
    fn transfer_partial_mix_leaves_pan_and_sends_and_full_mix_remaps_the_bus() {
        let a = with_send(song(0), 1, 2)
            .apply(
                &MixerAction::SetVolume {
                    id: TrackId(1).into(),
                    gain: 0.25,
                }
                .into(),
            )
            .unwrap();
        let b = with_send(song(10), 11, 14)
            .apply(
                &MixerAction::SetPan {
                    id: TrackId(11).into(),
                    pan: 0.4,
                }
                .into(),
            )
            .unwrap();
        let map = suggest(&a, &b);
        let plan = preview(&a, &b, &map, &[true, false, false, false, false, false, false]).unwrap();
        let after = b.apply_all(&plan.actions).unwrap();
        assert_eq!(after.mixer.strip(TrackId(11)).gain, 0.25);
        assert_eq!(after.mixer.strip(TrackId(11)).pan, 0.4);
        assert_eq!(after.routing, b.routing);
        let full = preview(&a, &b, &map, &[true; 7]).unwrap();
        let after = b.apply_all(&full.actions).unwrap();
        assert_eq!(after.routing.sends()[0].to_track_id(), Some(TrackId(12)));
        let skip = preview(&a, &b, &Mapping::from([(TrackId(1), TrackId(11))]), &[true; 7]).unwrap();
        assert!(!skip.notices.is_empty());
        assert_eq!(b.apply_all(&skip.actions).unwrap().routing, b.routing);
    }

    #[test]
    fn transfer_installs_a_new_chain_without_reusing_a_slot() {
        let insert = |p: ProjectState, track| {
            let (_, crate::Edit::Project(edit)) = crate::inserts::add(&p, Owner::Track(TrackId(track)), "fts:eq").unwrap() else {
                panic!()
            };
            p.apply(&edit).unwrap()
        };
        let a = insert(song(0), 1);
        let b = insert(song(10), 14);
        let plan = preview(&a, &b, &suggest(&a, &b), &[true; 7]).unwrap();
        let after = b.apply_all(&plan.actions).unwrap();
        assert_eq!(after.effects.block(1).unwrap().0, Owner::Track(TrackId(14)));
        assert_eq!(after.effects.block(2).unwrap().0, Owner::Track(TrackId(11)));
    }

    #[test]
    fn transfer_keeps_replacements_linked_to_the_new_original_id() {
        let mut chain = effect_chains::new_chain(Owner::Track(TrackId(5)));
        let mut replacement = signal::Block::signal("9", "eq");
        replacement.replaces = Some("8".into());
        chain.lanes[0].blocks = vec![signal::Block::signal("8", "eq"), replacement];
        fresh_chain(&mut chain, None, &mut 15, &mut BTreeMap::new()).unwrap();
        assert_eq!(chain.lanes[0].blocks[1].replaces.as_deref(), Some("15"));
    }
}
