//! The effects that ours took the place of: kept in their chains, off and
//! not loaded, with their settings and automation, and out of every list of
//! what a chain does. A strip says how many it keeps; from there they're
//! brought back or deleted, one or the whole song's.

use std::collections::BTreeSet;

use effect_chains::{BlockId, Owner};
use project::ProjectState;
use signal::{Block, ChainAction};

use crate::inserts::{Ask, block_name, effects, removed, step};
use crate::list::Row;

/// One kept effect, and what's of ours in its place: one effect, or a few
/// in a row where the original did the work of several.
#[derive(Debug, Clone)]
pub struct Original<'a> {
    pub owner: Owner,
    pub layer: &'a str,
    pub block: &'a Block,
    pub ours: Vec<&'a Block>,
}

/// Every one the song keeps, chain by chain in order.
#[must_use]
pub fn all(project: &ProjectState) -> Vec<Original<'_>> {
    project.effects.chains().iter().flat_map(|chain| on(project, chain.owner)).collect()
}

/// `owner`'s chain's.
#[must_use]
pub fn on(project: &ProjectState, owner: Owner) -> Vec<Original<'_>> {
    let lanes = project.effects.chain(owner).map_or(&[][..], |chain| &chain.lanes);
    let all = || lanes.iter().flat_map(|lane| &lane.blocks);
    lanes
        .iter()
        .flat_map(|lane| lane.blocks.iter().map(move |block| (lane.name.as_str(), block)))
        .filter(|(_, block)| block.unloaded)
        .filter_map(|(layer, block)| {
            let ours: Vec<&Block> = all().filter(|ours| ours.replaces.as_ref() == Some(&block.id)).collect();
            (!ours.is_empty()).then_some(Original { owner, layer, block, ours })
        })
        .collect()
}

/// The one insert `id` stands in for, if it's still kept.
#[must_use]
pub fn of(project: &ProjectState, id: BlockId) -> Option<Original<'_>> {
    let (owner, ..) = project.effects.block(id.0)?;
    let id = id.0.to_string();
    on(project, owner)
        .into_iter()
        .find(|kept| kept.ours.iter().any(|ours| ours.id == id))
}

/// Whether `block` is one that `owner`'s chain only keeps.
pub(crate) fn keeps(project: &ProjectState, owner: Owner) -> BTreeSet<String> {
    on(project, owner).into_iter().map(|kept| kept.block.id.clone()).collect()
}

/// These back in their places with their settings, and ours gone, as one step.
fn brought_back(project: &ProjectState, originals: &[Original<'_>]) -> Ask {
    let actions = originals.iter().flat_map(|kept| {
        let mut back = vec![effects(
            kept.owner,
            ChainAction::SetBlockUnloaded {
                layer: kept.layer.into(),
                block: kept.block.id.clone(),
                unloaded: false,
            },
        )];
        let lanes = project.effects.chain(kept.owner).map_or(&[][..], |chain| &chain.lanes);
        back.extend(kept.ours.iter().filter_map(|ours| {
            let layer = lanes.iter().find(|lane| lane.blocks.iter().any(|block| block.id == ours.id))?;
            Some(effects(
                kept.owner,
                ChainAction::RemoveBlock {
                    layer: layer.name.clone(),
                    block: ours.id.clone(),
                },
            ))
        }));
        back
    });
    Ask::Edit(step(actions.collect()))
}

/// These gone for good, as one step. What's heard doesn't change.
fn deleted(project: &ProjectState, originals: &[Original<'_>]) -> Ask {
    let owners: Vec<Owner> = originals.iter().fold(Vec::new(), |mut owners, kept| {
        if !owners.contains(&kept.owner) {
            owners.push(kept.owner);
        }
        owners
    });
    let actions = owners.into_iter().flat_map(|owner| {
        let mine = originals.iter().filter(|kept| kept.owner == owner);
        let blocks: Vec<_> = mine.map(|kept| (kept.layer.to_owned(), kept.block.clone())).collect();
        removed(project, owner, &blocks)
    });
    Ask::Edit(step(actions.collect()))
}

/// `3 originals`: what a strip says it keeps.
#[must_use]
pub fn count_words(count: usize) -> String {
    match count {
        1 => "1 original".into(),
        count => format!("{count} originals"),
    }
}

/// The list a strip's originals open: each one of `owner`'s back, and the
/// whole song's brought back or deleted.
#[must_use]
pub fn menu(project: &ProjectState, owner: Owner) -> Vec<Row<Ask>> {
    let pick = |label: String, edit: Ask| Row::Pick {
        label,
        checked: false,
        edit,
    };
    let (here, song) = (on(project, owner), all(project));
    if song.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<Row<Ask>> = here
        .iter()
        .map(|kept| {
            let label = format!("Bring back {}", block_name(kept.block));
            pick(label, brought_back(project, std::slice::from_ref(kept)))
        })
        .collect();
    if !here.is_empty() {
        rows.push(Row::Separator);
    }
    rows.push(pick(
        format!("Whole song: bring back {}", count_words(song.len())),
        brought_back(project, &song),
    ));
    rows.push(pick(
        format!("Whole song: delete {}", count_words(song.len())),
        deleted(project, &song),
    ));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, inserts};
    use track::{Track, TrackId};

    const VOCAL: Owner = Owner::Track(TrackId(1));
    const BASS: Owner = Owner::Track(TrackId(2));

    fn applied(song: &ProjectState, edit: &Edit) -> ProjectState {
        match edit {
            Edit::Project(action) => song.apply(action),
            Edit::Together(actions) => song.apply_all(actions),
            other => panic!("an edit of the song: {other:?}"),
        }
        .expect("allowed")
    }

    /// `(before, after)`: an EQ and a compressor on the vocal and a gate on
    /// the bass, and each with one of ours before it, the first ones off.
    fn replaced() -> (ProjectState, ProjectState) {
        let mut before = ProjectState::from_parts([Track::new(TrackId(1), "Vocal"), Track::new(TrackId(2), "Bass")], []);
        for (owner, effect) in [(VOCAL, "fts:eq"), (VOCAL, "fts:comp"), (BASS, "fts:gate")] {
            before = applied(&before, &inserts::add(&before, owner, effect).expect("added").1);
        }
        let mut after = before.clone();
        for (owner, id, at) in [(VOCAL, 1, 0), (VOCAL, 2, 2), (BASS, 3, 0)] {
            let off = ChainAction::SetBlockUnloaded {
                layer: signal::MAIN.into(),
                block: id.to_string(),
                unloaded: true,
            };
            let mut ours = Block::signal((id + 10).to_string(), "saturation");
            ours.replaces = Some(id.to_string());
            let add = ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: ours,
                at: Some(at),
            };
            after = after.apply_all(&[effects(owner, off), effects(owner, add)]).expect("allowed");
        }
        (before, after)
    }

    fn slots(song: &ProjectState, owner: Owner) -> Vec<u64> {
        crate::fx_rows(song, owner).iter().map(|row| row.slot.0).collect()
    }

    fn picked(song: &ProjectState, owner: Owner, label: &str) -> ProjectState {
        let rows = menu(song, owner);
        let edit = rows.iter().find_map(|row| match row {
            Row::Pick {
                label: named,
                edit: Ask::Edit(edit),
                ..
            } if named == label => Some(edit),
            _ => None,
        });
        applied(song, edit.unwrap_or_else(|| panic!("{label} in {rows:?}")))
    }

    #[test]
    fn what_ours_replaced_is_counted_not_listed() {
        let (before, after) = replaced();
        assert_eq!((slots(&before, VOCAL), slots(&after, VOCAL)), (vec![1, 2], vec![11, 12]));
        assert_eq!((on(&before, VOCAL).len(), on(&after, VOCAL).len(), all(&after).len()), (0, 2, 3));
        assert_eq!(of(&after, BlockId(12)).map(|kept| kept.block.id.as_str()), Some("2"));
        assert!(menu(&before, VOCAL).is_empty());
        // Only off, with nothing in its place: still the chain's own.
        let off = ChainAction::RemoveBlock {
            layer: signal::MAIN.into(),
            block: "12".into(),
        };
        assert_eq!(slots(&after.apply(&effects(VOCAL, off)).expect("allowed"), VOCAL), [11, 2]);
    }

    #[test]
    fn one_that_two_of_ours_replaced_comes_back_alone() {
        let (before, after) = replaced();
        let mut second = Block::signal("21", "limiter");
        second.replaces = Some("1".into());
        let add = ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: second,
            at: Some(1),
        };
        let after = after.apply(&effects(VOCAL, add)).expect("allowed");
        assert_eq!((slots(&after, VOCAL), on(&after, VOCAL).len()), (vec![11, 21, 12], 2));
        assert_eq!(of(&after, BlockId(21)).map(|kept| kept.block.id.as_str()), Some("1"));
        assert_eq!(slots(&picked(&after, VOCAL, "Bring back EQ"), VOCAL), [1, 12]);
        assert_eq!(picked(&after, VOCAL, "Whole song: bring back 3 originals").effects, before.effects);
    }

    #[test]
    fn they_come_back_one_or_all_or_are_deleted_in_one_step() {
        let (before, after) = replaced();
        let one = picked(&after, VOCAL, "Bring back Compressor");
        assert_eq!((slots(&one, VOCAL), slots(&one, BASS)), (vec![11, 2], vec![13]));
        assert_eq!(picked(&after, BASS, "Whole song: bring back 3 originals").effects, before.effects);
        let ours = picked(&after, VOCAL, "Whole song: delete 3 originals");
        assert_eq!((slots(&ours, VOCAL), slots(&ours, BASS)), (vec![11, 12], vec![13]));
        assert!([1, 2, 3].iter().all(|id| ours.effects.block(*id).is_none()));
        assert!(all(&ours).is_empty() && of(&ours, BlockId(11)).is_none());
    }
}
