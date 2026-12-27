use super::*;
use effect_chains::Owner;
use mixer::MixerAction;
use project::ProjectAction;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Groups = BTreeSet<String>;
pub(super) type Levels = BTreeMap<TrackId, [Option<f64>; 2]>;

pub(super) fn group(song: &ProjectState, id: TrackId) -> String {
    let path = transfer::label(song, id);
    let name = path.split(" / ").next().unwrap_or_default();
    let lower = name.to_lowercase();
    if lower.contains("verb") || lower.contains("return") || lower.ends_with(" bus") {
        "Returns and buses".into()
    } else if lower.contains("vocal") || lower.starts_with("scream") {
        "Vocals".into()
    } else if lower.contains("gtr") || lower.contains("guitar") {
        "Guitars".into()
    } else if matches!(lower.as_str(), "drums" | "kit" | "drum kit") {
        "Drums".into()
    } else if lower == "bass" {
        "Bass".into()
    } else {
        name.to_owned()
    }
}

pub(super) fn groups(song: &ProjectState) -> Groups {
    song.tracks.all().iter().map(|t| group(song, t.id)).collect()
}

fn role(song: &ProjectState, id: TrackId) -> String {
    let path = transfer::label(song, id).to_lowercase();
    let mut parts = path
        .split(" / ")
        .skip(1)
        .filter(|s| !matches!(*s, "sum" | "drum kit"))
        .collect::<Vec<_>>();
    if parts.is_empty() {
        parts.push(path.split(" / ").next().unwrap_or_default());
    }
    format!("{}/{}", group(song, id), parts.join("/"))
}

pub(super) fn suggest(source: &ProjectState, target: &ProjectState) -> Mapping {
    let mut map = transfer::suggest(source, target);
    let index = |s: &ProjectState| {
        let mut rows = BTreeMap::<String, Vec<TrackId>>::new();
        for t in s.tracks.all().iter().filter(|t| !t.name.trim().is_empty()) {
            rows.entry(role(s, t.id)).or_default().push(t.id);
        }
        rows
    };
    let to = index(target);
    for (key, from) in index(source) {
        if let ([a], Some([b])) = (from.as_slice(), to.get(&key).map(Vec::as_slice))
            && !map.values().any(|id| id == b)
        {
            map.entry(*a).or_insert(*b);
        }
    }
    map
}

pub(super) fn defaults(source: &ProjectState, target: &ProjectState, map: &Mapping) -> Groups {
    let mut selected = groups(source);
    for t in target.tracks.all() {
        let id = t.id;
        let s = target.mixer.strip(id);
        if s.gain != 1.
            || s.trim != 0.
            || s.pan != 0.
            || s.width != 1.
            || s.muted
            || s.soloed
            || s.inverted
            || !target.routing.parent_send(id)
            || target.routing.sends_from(id).next().is_some()
            || target
                .automation
                .envelopes()
                .iter()
                .any(|e| automation::track_of(&e.target) == Some(id))
            || [Owner::Track(id), Owner::Input(id)].iter().any(|o| {
                target
                    .effects
                    .chain(*o)
                    .is_some_and(|c| c.lanes.iter().any(|l| !l.blocks.is_empty()))
            })
        {
            selected.remove(&group(target, id));
            for (from, _) in map.iter().filter(|(_, to)| **to == id) {
                selected.remove(&group(source, *from));
            }
        }
    }
    selected
}

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub groups: Option<Groups>,
    pub folders: bool,
    pub colours: bool,
    pub native: bool,
    pub originals: bool,
    pub levels: Levels,
}

pub(super) fn selected(source: &ProjectState, map: &Mapping, groups: &Groups) -> Mapping {
    map.iter()
        .filter(|(a, _)| groups.contains(&group(source, **a)))
        .map(|(&a, &b)| (a, b))
        .collect()
}

pub(super) fn plan(
    source: &ProjectState,
    target: &ProjectState,
    map: &Mapping,
    parts: &[bool; 7],
    extra: &Options,
) -> Result<transfer::Plan, String> {
    let mut plan = transfer::preview(source, target, map, parts)?;
    if extra.originals && extra.native {
        return Err("Choose saved plug-ins or Session effects".into());
    }
    if extra.native || extra.originals {
        for edit in &mut plan.actions {
            if let ProjectAction::Effects(e) = edit
                && let signal::ChainAction::ReplaceChain { chain } = &mut e.action
            {
                for lane in &mut chain.lanes {
                    let paired = lane.blocks.iter().filter_map(|b| b.replaces.clone()).collect::<BTreeSet<_>>();
                    if extra.originals {
                        lane.blocks.retain(|block| block.replaces.is_none());
                        for block in &mut lane.blocks {
                            if paired.contains(&block.id) {
                                block.unloaded = false;
                                plan.notices.push(format!("Restore {}", block.name));
                            }
                        }
                        continue;
                    }
                    for b in &mut lane.blocks {
                        if matches!(b.kind, signal::BlockKind::Signal(_)) || paired.contains(&b.id) {
                            continue;
                        }
                        let Some(native) = crate::replace::substitute(&b.kind.processor().id) else {
                            plan.notices.push(format!("{} · no native replacement, bypassed", b.name));
                            b.bypass = true;
                            continue;
                        };
                        let mut new = signal::Block::signal(b.id.clone(), native);
                        let details = crate::replace::settings(b, &mut new);
                        for (key, value) in &b.params {
                            if native == "eq" && key == "556" && (0.0..=1.0).contains(value) {
                                new.params.insert("output_gain".into(), 72.0 * value - 36.0);
                            } else {
                                plan.notices.push(format!("{} · original only {key}={value}", b.name));
                            }
                        }
                        plan.notices.push(format!("{} → {native} · {details}", b.name));
                        b.kind = new.kind;
                        b.name = mixer_view_model::inserts::effect_name(&format!("fts:{native}")).into();
                        b.params = new.params;
                        b.state = None;
                    }
                }
            }
        }
    }
    for (&from, &to) in map {
        if extra.colours {
            let color = source.mixer.look(from).color;
            if target.mixer.look(to).color != color {
                plan.actions.push(MixerAction::SetColor { id: to, color }.into());
            }
        }
        if extra.folders {
            let parent = match source.tracks.get(from).unwrap().parent {
                Some(id) => match map.get(&id) {
                    Some(p) => Some(*p),
                    None => {
                        plan.notices
                            .push(format!("Keep folder for #{} · parent {} unmatched", to.0, title(source, id)));
                        continue;
                    }
                },
                None => None,
            };
            if target.tracks.get(to).unwrap().parent != parent {
                let pos = target.tracks.index_of(to).unwrap() as u32;
                plan.actions.push(track::TrackAction::MoveTrack { id: to, to: pos, parent }.into());
            }
        }
    }
    for (&from, &[a, b]) in &extra.levels {
        let Some(&id) = map.get(&from) else {
            return Err(format!("Match and select #{} before trimming", from.0));
        };
        let (Some(a), Some(b)) = (a, b) else {
            return Err(format!("Enter both RMS levels in dBFS for #{}", id.0));
        };
        let db = a - b;
        if !(mixer::MIN_TRIM..=mixer::MAX_TRIM).contains(&db) {
            return Err(format!("Input trim for #{} outside ±24 dB", id.0));
        }
        plan.notices.insert(0, format!("{} · input trim {db:+.2} dB", title(target, id)));
        // A measured match replaces the snapshot trim, even if the destination already matches.
        plan.actions
            .retain(|a| !matches!(a, ProjectAction::Mixer(MixerAction::SetTrim { id: track, .. }) if *track==id));
        if target.mixer.strip(id).trim != db {
            plan.actions.push(MixerAction::SetTrim { id, db }.into());
        }
    }
    target.apply_all(&plan.actions).map_err(|e| e.to_string())?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_a_mixed_group_and_sets_one_input_trim() {
        let id = TrackId(1);
        let source = ProjectState::from_parts([track::Track::new(id, "Bass")], []);
        let target = source.apply(&MixerAction::SetVolume { id: id.into(), gain: 0.5 }.into()).unwrap();
        let map = suggest(&source, &target);
        assert!(defaults(&source, &target, &map).is_empty());
        let mut extra = Options::default();
        extra.levels.insert(id, [None, Some(-25.)]);
        assert!(plan(&source, &target, &map, &[false; 7], &extra).is_err());
        extra.levels.insert(id, [Some(-22.), Some(-25.)]);
        let p = plan(&source, &target, &map, &[false; 7], &extra).unwrap();
        let after = target.apply_all(&p.actions).unwrap();
        assert_eq!(after.mixer.strip(id).gain, 0.5);
        assert_eq!(after.mixer.strip(id).trim, 3.);
        let mut parts = [false; 7];
        parts[0] = true;
        let same = plan(&source, &after, &map, &parts, &extra).unwrap();
        assert_eq!(after.apply_all(&same.actions).unwrap().mixer.strip(id).trim, 3.);
        extra.levels.insert(id, [Some(-5.), Some(-40.)]);
        assert!(plan(&source, &target, &map, &[false; 7], &extra).is_err());
    }

    #[test]
    fn recognises_the_saved_tape_processor() {
        assert_eq!(crate::replace::substitute("8D067533D8A0491DBAA36C064C6ABBFB"), Some("saturation"));
    }
    #[test]
    fn matching_a_kit_ignores_an_intermediate_sum() {
        let build = |name: &str, middle: bool| {
            let mut rows = vec![track::Track::new(TrackId(1), name)];
            for (id, label) in [(2, "Sum"), (3, "Kick"), (4, "In")] {
                if !middle && id == 2 {
                    continue;
                }
                let mut t = track::Track::new(TrackId(id), label);
                t.parent = Some(rows.last().unwrap().id);
                rows.push(t);
            }
            ProjectState::from_parts(rows, [])
        };
        let a = build("Drums", true);
        let b = build("Kit", false);
        assert_eq!(role(&a, TrackId(4)), role(&b, TrackId(4)));
        assert_eq!(suggest(&a, &b).get(&TrackId(4)), Some(&TrackId(4)));
    }
}
