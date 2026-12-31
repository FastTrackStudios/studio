//! Organising the Inspector's groups: what each row's menu offers, and the
//! edits a pick comes to. A chain's groups are its modules
//! (`signal::ChainAction`); a rig's are its layout's, saved in its profile
//! (`signal_performance::GroupEdit`). Each pick is one step to undo.

use effect_chains::{EffectsAction, Owner};
use mixer_view_model::list::Row as MenuRow;
use project::{ProjectAction, ProjectState};
use signal::{ChainAction, Layer, Phase};
use signal_performance::{GroupEdit, Profile, ProfileEdit, SlotAt};

/// What a row of the list is, for its menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Of {
    /// Module `module` of a chain's layer.
    Group { layer: String, module: String },
    /// A block of a chain.
    Block { layer: String, block: String },
    /// A group of the rig.
    RigGroup(String),
    /// A slot of one.
    RigSlot(SlotAt),
}

/// What a pick asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// These, as one step.
    Edits(Vec<ChainAction>),
    Rig(GroupEdit),
    /// The group's name typed in its row.
    Rename,
    /// A new group with this in it, named in its row once it's there.
    NewNamed,
}

/// The groups a mix is organised in, and their phases: a block put in one
/// is of that phase too.
const MIX: [(&str, Phase); 3] = [("Rescue", Phase::Rescue), ("Tone", Phase::Tone), ("Polish", Phase::Polish)];

/// A new group's name until it's typed.
const NEW: &str = "Group";

fn pick(label: impl Into<String>, edit: Do) -> MenuRow<Do> {
    MenuRow::Pick {
        label: label.into(),
        checked: false,
        edit,
    }
}

/// `layer`'s groups in the order they're heard: by their first block, the
/// empty ones last.
#[must_use]
pub fn in_order(layer: &Layer) -> Vec<&signal::Module> {
    let mut modules: Vec<_> = layer.modules.iter().collect();
    modules.sort_by_key(|module| {
        let first = layer.blocks.iter().position(|block| block.module.as_ref() == Some(&module.id));
        first.unwrap_or(usize::MAX)
    });
    modules
}

/// An id and a name not taken in `layer`, from `name`.
fn free(layer: &Layer, name: &str) -> (String, String) {
    let names: Vec<&str> = layer.modules.iter().map(|module| module.name.as_str()).collect();
    let name = signal_performance::free_name(name, &names);
    let base = signal_performance::slug(&name);
    let id = std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| layer.module(id).is_none())
        .expect("one of them is free");
    (id, name)
}

/// The phase the group called `name` is of, if it's one of a mix's.
fn phase_of(name: &str) -> Option<Phase> {
    MIX.iter().find(|(of, _)| of.eq_ignore_ascii_case(name)).map(|(_, phase)| *phase)
}

/// `block`'s phase as its group `name` has it, when that's another.
fn phased(layer: &Layer, block: &str, name: &str) -> Option<ChainAction> {
    let phase = phase_of(name)?;
    let is = layer.block(block)?.phase;
    (is != Some(phase)).then(|| ChainAction::SetBlockPhase {
        layer: layer.name.clone(),
        block: block.to_owned(),
        phase: Some(phase),
    })
}

/// Block `block` in a new group called `name`.
fn new_group(layer: &Layer, block: &str, name: &str) -> Vec<ChainAction> {
    let (module, name) = free(layer, name);
    let phase = phased(layer, block, &name);
    let made = ChainAction::CreateModule {
        layer: layer.name.clone(),
        module,
        name,
        blocks: vec![block.to_owned()],
    };
    std::iter::once(made).chain(phase).collect()
}

/// Block `block` in `module`, heard after what's in it already.
fn into_group(layer: &Layer, block: &str, module: &signal::Module) -> Vec<ChainAction> {
    let mut out = vec![ChainAction::SetBlockModule {
        layer: layer.name.clone(),
        block: block.to_owned(),
        module: Some(module.id.clone()),
    }];
    let others = layer.blocks.iter().filter(|other| other.id != block);
    let after = others
        .enumerate()
        .filter(|(_, other)| other.module.as_ref() == Some(&module.id))
        .last();
    if let Some((last, _)) = after {
        let to = last + 1;
        if layer.blocks.get(to).is_none_or(|there| there.id != block) {
            out.push(ChainAction::MoveBlock {
                layer: layer.name.clone(),
                block: block.to_owned(),
                to: u32::try_from(to).expect("a chain is short"),
                to_layer: None,
            });
        }
    }
    out.extend(phased(layer, block, &module.name));
    out
}

/// `module` moved past the group beside it, `later` or earlier in the
/// chain. None at the end it's at.
fn past(layer: &Layer, module: &str, later: bool) -> Option<ChainAction> {
    let order: Vec<_> = in_order(layer)
        .into_iter()
        .filter(|m| layer.module_blocks(&m.id).next().is_some())
        .collect();
    let at = order.iter().position(|m| m.id == module)?;
    let beside = order.get(if later { at + 1 } else { at.checked_sub(1)? })?;
    let mut rest = layer.blocks.iter().filter(|block| block.module.as_deref() != Some(module));
    let is = |block: &signal::Block| block.module.as_ref() == Some(&beside.id);
    let to = if later {
        rest.enumerate().filter(|(_, block)| is(block)).last()?.0 + 1
    } else {
        rest.position(is)?
    };
    Some(ChainAction::MoveModule {
        layer: layer.name.clone(),
        module: module.to_owned(),
        to: u32::try_from(to).expect("a chain is short"),
    })
}

fn chain_menu(layer: &Layer, of: &Of) -> Vec<MenuRow<Do>> {
    let name = || layer.name.clone();
    match of {
        Of::Group { module, .. } => {
            let Some(group) = layer.module(module) else { return Vec::new() };
            let mut rows = vec![
                pick("Rename…", Do::Rename),
                MenuRow::Pick {
                    label: "Bypass".into(),
                    checked: group.bypass,
                    edit: Do::Edits(vec![ChainAction::BypassModule {
                        layer: name(),
                        module: module.clone(),
                        bypass: !group.bypass,
                    }]),
                },
            ];
            for (label, later) in [("Earlier in the chain", false), ("Later in the chain", true)] {
                rows.push(past(layer, module, later).map_or_else(|| MenuRow::Dim(label.into()), |edit| pick(label, Do::Edits(vec![edit]))));
            }
            rows.push(MenuRow::Separator);
            rows.push(pick(
                "Ungroup",
                Do::Edits(vec![ChainAction::UngroupModule {
                    layer: name(),
                    module: module.clone(),
                }]),
            ));
            rows
        }
        Of::Block { block, .. } => {
            let Some(own) = layer.block(block).map(|block| block.module.clone()) else {
                return Vec::new();
            };
            let mut rows = Vec::new();
            for group in in_order(layer) {
                let within = own.as_ref() == Some(&group.id);
                rows.push(MenuRow::Pick {
                    label: group.name.clone(),
                    checked: within,
                    edit: Do::Edits(if within { Vec::new() } else { into_group(layer, block, group) }),
                });
            }
            if own.is_some() {
                let out = ChainAction::SetBlockModule {
                    layer: name(),
                    block: block.clone(),
                    module: None,
                };
                rows.push(pick("No group", Do::Edits(vec![out])));
            }
            if !rows.is_empty() {
                rows.push(MenuRow::Separator);
            }
            let missing = MIX
                .iter()
                .filter(|(of, _)| layer.modules.iter().all(|m| !m.name.eq_ignore_ascii_case(of)));
            rows.extend(missing.map(|(of, _)| pick(format!("New group: {of}"), Do::Edits(new_group(layer, block, of)))));
            rows.push(pick("New group…", Do::NewNamed));
            rows
        }
        Of::RigGroup(_) | Of::RigSlot(_) => Vec::new(),
    }
}

fn rig_menu(profile: &Profile, of: &Of) -> Vec<MenuRow<Do>> {
    let groups = profile.groups();
    match of {
        Of::RigGroup(name) => {
            let Some(at) = groups.iter().position(|group| group.name == *name) else {
                return Vec::new();
            };
            let off = profile.group_is_off(name);
            let mut rows = vec![
                pick("Rename…", Do::Rename),
                MenuRow::Pick {
                    label: "Bypass".into(),
                    checked: off,
                    edit: Do::Rig(GroupEdit::Bypass {
                        group: name.clone(),
                        bypass: !off,
                    }),
                },
            ];
            let places = [
                ("Earlier in the list", at.checked_sub(1)),
                ("Later in the list", Some(at + 1).filter(|to| *to < groups.len())),
            ];
            rows.extend(places.map(|(label, to)| match to {
                Some(to) => pick(label, Do::Rig(GroupEdit::Move { group: name.clone(), to })),
                None => MenuRow::Dim(label.into()),
            }));
            if !groups[at].bare {
                rows.push(MenuRow::Separator);
                rows.push(pick("Ungroup", Do::Rig(GroupEdit::Dissolve { group: name.clone() })));
            }
            rows
        }
        Of::RigSlot(slot) => {
            let mut rows: Vec<_> = groups
                .iter()
                .filter(|group| group.name != slot.group)
                .map(|group| {
                    let into = group.name.clone();
                    let edit = GroupEdit::MoveSlot { slot: slot.clone(), into };
                    pick(group.name.clone(), Do::Rig(edit))
                })
                .collect();
            rows.push(MenuRow::Separator);
            rows.push(pick("New group…", Do::NewNamed));
            rows
        }
        Of::Group { .. } | Of::Block { .. } => Vec::new(),
    }
}

fn layer_of<'a>(project: &'a ProjectState, track: track::TrackId, of: &Of) -> Option<&'a Layer> {
    let (Of::Group { layer, .. } | Of::Block { layer, .. }) = of else {
        return None;
    };
    project.effects.chain(Owner::Track(track))?.layer(layer)
}

/// The menu of row `of` of `track`'s list; empty when it isn't there any more.
#[must_use]
pub fn menu(project: &ProjectState, track: track::TrackId, of: &Of) -> Vec<MenuRow<Do>> {
    match of {
        Of::RigGroup(_) | Of::RigSlot(_) => studio_engine::rig::profile_on(project, track).map(|rig| rig_menu(&rig, of)),
        Of::Group { .. } | Of::Block { .. } => layer_of(project, track, of).map(|layer| chain_menu(layer, of)),
    }
    .unwrap_or_default()
}

/// A rig's groups edited: the profile put back in its fx.
///
/// # Errors
/// The profile's own rule refused it, in its words, or there's no rig.
fn rig_edit(project: &ProjectState, track: track::TrackId, edit: GroupEdit) -> Result<Vec<ProjectAction>, String> {
    let gone = || "The track holds no rig".to_owned();
    let mut rig = studio_engine::rig::profile_on(project, track).ok_or_else(gone)?;
    rig.edit(ProfileEdit::Groups(edit)).map_err(|why| why.to_string())?;
    Ok(vec![
        studio_engine::rig::profile_edit(project, track, &rig).ok_or_else(gone)?.into(),
    ])
}

/// `edits` of `track`'s chain.
fn chain_edits(track: track::TrackId, edits: impl IntoIterator<Item = ChainAction>) -> Vec<ProjectAction> {
    let owner = Owner::Track(track);
    edits.into_iter().map(|action| EffectsAction { owner, action }.into()).collect()
}

/// What picking `asked` on row `of` does to the song, and the group to be
/// named next, when it's one just made. [`Do::Rename`] does nothing yet.
///
/// # Errors
/// Why it can't, in words.
pub fn picked(project: &ProjectState, track: track::TrackId, of: &Of, asked: Do) -> Result<(Vec<ProjectAction>, Option<Of>), String> {
    match asked {
        Do::Edits(edits) => Ok((chain_edits(track, edits), None)),
        Do::Rig(edit) => Ok((rig_edit(project, track, edit)?, None)),
        Do::Rename => Ok((Vec::new(), Some(of.clone()))),
        Do::NewNamed => match of {
            Of::Block { layer: name, block } => {
                let layer = layer_of(project, track, of).ok_or("That effect isn't on the track any more")?;
                let edits = new_group(layer, block, NEW);
                let made = edits.iter().find_map(|edit| match edit {
                    ChainAction::CreateModule { module, .. } => Some(Of::Group {
                        layer: name.clone(),
                        module: module.clone(),
                    }),
                    _ => None,
                });
                Ok((chain_edits(track, edits), made))
            }
            Of::RigSlot(slot) => {
                let groups = studio_engine::rig::profile_on(project, track)
                    .map(|rig| rig.groups())
                    .unwrap_or_default();
                let names: Vec<&str> = groups.iter().map(|group| group.name.as_str()).collect();
                let name = signal_performance::free_name(NEW, &names);
                let edit = GroupEdit::New {
                    name: name.clone(),
                    slot: Some(slot.clone()),
                };
                Ok((rig_edit(project, track, edit)?, Some(Of::RigGroup(name))))
            }
            Of::Group { .. } | Of::RigGroup(_) => Ok((Vec::new(), None)),
        },
    }
}

/// Group `of` called `name`: nothing when that's what it's called, or no name.
///
/// # Errors
/// Why it can't, in words.
pub fn named(project: &ProjectState, track: track::TrackId, of: &Of, name: &str) -> Result<Vec<ProjectAction>, String> {
    let name = name.trim();
    match of {
        _ if name.is_empty() => Ok(Vec::new()),
        Of::Group { layer, module } => {
            let is = layer_of(project, track, of).and_then(|layer| layer.module(module));
            let same = is.is_none_or(|group| group.name == name);
            let edit = ChainAction::RenameModule {
                layer: layer.clone(),
                module: module.clone(),
                name: name.to_owned(),
            };
            Ok(chain_edits(track, (!same).then_some(edit)))
        }
        Of::RigGroup(group) if group == name => Ok(Vec::new()),
        Of::RigGroup(group) => rig_edit(
            project,
            track,
            GroupEdit::Rename {
                group: group.clone(),
                name: name.to_owned(),
            },
        ),
        Of::Block { .. } | Of::RigSlot(_) => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackId};

    const BASS: TrackId = TrackId(1);

    /// A track of four effects, in no group.
    fn song() -> ProjectState {
        let track = Track::new(BASS, "Bass");
        let song = ProjectState::from_parts([track], []);
        ["fts:gate", "fts:comp", "fts:eq", "fts:limiter"].iter().fold(song, |song, effect| {
            match mixer_view_model::inserts::add(&song, Owner::Track(BASS), effect) {
                Some((_, mixer_view_model::Edit::Project(add))) => song.apply(&add).expect("added"),
                _ => panic!("{effect} is offered"),
            }
        })
    }

    fn layer(song: &ProjectState) -> &Layer {
        &song.effects.chain(Owner::Track(BASS)).expect("its chain").lanes[0]
    }

    fn block(song: &ProjectState, at: usize) -> Of {
        let layer = layer(song);
        Of::Block {
            layer: layer.name.clone(),
            block: layer.blocks[at].id.clone(),
        }
    }

    fn group(song: &ProjectState, name: &str) -> Of {
        let layer = layer(song);
        let module = layer.modules.iter().find(|module| module.name == name).expect("the group");
        Of::Group {
            layer: layer.name.clone(),
            module: module.id.clone(),
        }
    }

    /// The song once `label` is picked in `of`'s menu.
    fn pick(song: &ProjectState, of: &Of, label: &str) -> ProjectState {
        let rows = menu(song, BASS, of);
        let asked = rows.iter().find_map(|row| match row {
            MenuRow::Pick { label: is, edit, .. } if is == label => Some(edit.clone()),
            _ => None,
        });
        let asked = asked.unwrap_or_else(|| panic!("{label} in {rows:?}"));
        let (edits, _) = picked(song, BASS, of, asked).expect("done");
        song.apply_all(&edits).expect("the song takes it")
    }

    /// Each block's place in the first song, and its group's name now.
    fn heard(first: &ProjectState, song: &ProjectState) -> Vec<(usize, Option<String>)> {
        let layer_now = layer(song);
        let of = |block: &signal::Block| {
            block
                .module
                .as_ref()
                .and_then(|id| layer_now.module(id))
                .map(|module| module.name.clone())
        };
        let was = |id: &str| {
            layer(first)
                .blocks
                .iter()
                .position(|block| block.id == id)
                .expect("the same blocks")
        };
        layer_now.blocks.iter().map(|block| (was(&block.id), of(block))).collect()
    }

    fn in_group(at: usize, name: &str) -> (usize, Option<String>) {
        (at, Some(name.to_owned()))
    }

    #[test]
    fn a_chain_is_organised_into_rescue_tone_and_polish() {
        let first = song();
        let mut now = pick(&first, &block(&first, 0), "New group: Rescue");
        now = pick(&now, &block(&now, 1), "New group: Tone");
        now = pick(&now, &block(&now, 3), "Rescue");
        assert_eq!(
            heard(&first, &now),
            [in_group(0, "Rescue"), in_group(3, "Rescue"), in_group(1, "Tone"), (2, None)],
            "beside the group's own"
        );
        let rescued = layer(&now).blocks.iter().filter(|block| block.phase == Some(Phase::Rescue));
        assert_eq!(rescued.count(), 2, "of the phase too");
        now = pick(&now, &group(&now, "Rescue"), "Later in the chain");
        assert_eq!(
            heard(&first, &now)[..3],
            [in_group(1, "Tone"), in_group(0, "Rescue"), in_group(3, "Rescue")]
        );
        let last = menu(&now, BASS, &group(&now, "Rescue"));
        assert!(last.contains(&MenuRow::Dim("Later in the chain".into())), "{last:?}");
        now = pick(&now, &group(&now, "Rescue"), "Earlier in the chain");
        assert_eq!(heard(&first, &now)[0], in_group(0, "Rescue"));
    }

    #[test]
    fn a_group_off_or_taken_apart_leaves_each_blocks_own_switch() {
        let first = song();
        let mut now = pick(&first, &block(&first, 0), "New group: Tone");
        now = pick(&now, &block(&now, 1), "Tone");
        let of = |song: &ProjectState| layer(song).blocks.iter().map(|block| block.bypass).collect::<Vec<_>>();
        let Of::Block { layer: name, block: gate } = block(&now, 0) else {
            unreachable!()
        };
        let off = ChainAction::BypassBlock {
            layer: name,
            block: gate,
            bypass: true,
        };
        now = now.apply_all(&chain_edits(BASS, [off])).expect("bypassed");
        let own = of(&now);
        assert_eq!(own, [true, false, false, false]);
        now = pick(&now, &group(&now, "Tone"), "Bypass");
        assert!(layer(&now).modules[0].bypass);
        assert_eq!(of(&now), own);
        let back = pick(&now, &group(&now, "Tone"), "Bypass");
        assert!(!layer(&back).modules[0].bypass);
        assert_eq!(of(&back), own);
        now = pick(&now, &group(&now, "Tone"), "Ungroup");
        assert_eq!((of(&now), layer(&now).modules.len()), (own, 0));
    }

    #[test]
    fn a_new_group_is_named_once_its_there() {
        let first = song();
        let on = block(&first, 1);
        let (edits, next) = picked(&first, BASS, &on, Do::NewNamed).expect("made");
        let now = first.apply_all(&edits).expect("made");
        let of = next.expect("to be named");
        assert_eq!(of, group(&now, NEW));
        let renamed = now.apply_all(&named(&now, BASS, &of, " Warmth ").expect("named")).expect("named");
        assert_eq!(layer(&renamed).modules[0].name, "Warmth");
        assert!(
            named(&renamed, BASS, &of, "Warmth").expect("the same").is_empty(),
            "nothing to undo"
        );
        assert!(named(&renamed, BASS, &of, " ").expect("none").is_empty());
    }

    /// The song with the guitar's rig on its track.
    fn rigged() -> ProjectState {
        let song = ProjectState::from_parts([Track::new(BASS, "Guitar")], []);
        let Some((_, mixer_view_model::Edit::Project(ProjectAction::Effects(mut add)))) =
            mixer_view_model::inserts::add(&song, Owner::Track(BASS), "fts:comp")
        else {
            panic!("an insert is offered")
        };
        let ChainAction::AddBlock { block, .. } = &mut add.action else {
            panic!("a block added")
        };
        block.kind = signal::BlockKind::from_processor(&plugin_host::PluginId::parse("fts:signal").unwrap(), String::new());
        block.params.clear();
        block.state = Some(serde_json::to_string(&signal_performance::worship_guitar("")).unwrap());
        song.apply(&add.into()).expect("added")
    }

    #[test]
    fn a_rigs_groups_are_saved_in_its_profile() {
        let first = rigged();
        let slot = Of::RigSlot(SlotAt {
            group: "Time".into(),
            slot: "VERB 1".into(),
        });
        let (edits, next) = picked(&first, BASS, &slot, Do::NewNamed).expect("made");
        assert_eq!(edits.len(), 1, "one step");
        let now = first.apply_all(&edits).expect("the song takes it");
        let of = next.expect("to be named");
        let now = now.apply_all(&named(&now, BASS, &of, "Space").expect("named")).expect("named");
        let space = Of::RigGroup("Space".into());
        let now = pick(&now, &space, "Bypass");
        let saved = session_text::from_text(&session_text::to_text(&now)).expect("read back");
        let rig = studio_engine::rig::profile_on(&saved, BASS).expect("its rig");
        assert!(rig.layout.iter().any(|group| group.name == "Space" && group.slots.len() == 1));
        assert!(rig.group_is_off("Space"));
        assert_eq!(
            named(&now, BASS, &space, "Drive"),
            Err("\"Drive\" is taken".to_owned()),
            "told, not done"
        );
        let apart = pick(&now, &space, "Ungroup");
        let rig = studio_engine::rig::profile_on(&apart, BASS).expect("its rig");
        assert!(
            rig.groups()
                .iter()
                .any(|group| group.bare && group.slots.iter().any(|slot| slot.name == "VERB 1"))
        );
    }
}
