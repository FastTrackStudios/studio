//! Where something picked in the browser goes, and what putting it there
//! does: one rule for a press, a drop and Enter, giving ordinary project
//! actions that run as one step.
//!
//! | put | an effect | an instrument |
//! |---|---|---|
//! | on a track | after what's there | first, in place of the instrument there |
//! | before or after an effect | in that gap | the same |
//! | over an effect | in its place, which it keeps (its number, its module) | the same |
//! | on a new track | a track named after it, with it | the same, armed and heard |

use effect_chains::{BlockId, Owner};
use mixer::{Input, MixerAction, Monitoring};
use project::{ProjectAction, ProjectState};
use signal::{Block, ChainAction};
use track::{Track, TrackAction, TrackId};

use crate::{
    Edit,
    inserts::{effects, first_layer},
};

/// Where it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// On this chain.
    On(Owner),
    /// In the gap before this effect.
    Before(BlockId),
    /// In the gap after it.
    After(BlockId),
    /// Instead of this effect.
    Over(BlockId),
    NewTrack,
}

impl Place {
    #[must_use]
    pub fn on(track: TrackId) -> Place {
        Place::On(Owner::Track(track))
    }

    /// The effect it's told by, where it is.
    #[must_use]
    pub fn by(self) -> Option<BlockId> {
        match self {
            Place::Before(by) | Place::After(by) | Place::Over(by) => Some(by),
            Place::On(_) | Place::NewTrack => None,
        }
    }

    /// The chain it's in; none for a new track's, or once its effect is gone.
    #[must_use]
    pub fn owner(self, project: &ProjectState) -> Option<Owner> {
        match self {
            Place::On(owner) => Some(owner),
            Place::NewTrack => None,
            Place::Before(by) | Place::After(by) | Place::Over(by) => project.effects.block(by.0).map(|(owner, ..)| owner),
        }
    }
}

/// What it became: its number, the track made for it, the step that does it.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub block: BlockId,
    pub track: Option<TrackId>,
    pub edit: Edit,
}

/// `block` put at `place`, called `name`. `plays_notes` says which kinds
/// are instruments, a host's plug-ins too.
///
/// # Errors
///
/// Said to the person: the effect it was to go by is gone; an instrument
/// where no notes come (a master's or an item's chain).
pub fn place(
    project: &ProjectState,
    block: Block,
    name: &str,
    place: Place,
    plays_notes: &dyn Fn(&signal::BlockKind) -> bool,
) -> Result<Placed, String> {
    let instrument = plays_notes(&block.kind);
    let number = project.next_block();
    let gone = || "The effect it was to go by isn't there any more".to_owned();
    let into = place.owner(project);
    if into.is_none() && place != Place::NewTrack {
        return Err(gone());
    }
    if instrument && into.is_some_and(|owner| !matches!(owner, Owner::Track(_))) {
        return Err("An instrument goes on a track: only a track has notes to play it".into());
    }
    let numbered = |block: Block| Block {
        id: number.to_string(),
        ..block
    };
    let add = |owner, layer, at| {
        let block = numbered(block.clone());
        Ok::<_, String>((BlockId(number), vec![effects(owner, ChainAction::AddBlock { layer, block, at })]))
    };
    let (id, track, actions) = match place {
        Place::On(owner) => {
            let there = instrument.then(|| project.effects.chain(owner)).flatten().and_then(|chain| {
                chain
                    .lanes
                    .iter()
                    .flat_map(|lane| &lane.blocks)
                    .find(|block| plays_notes(&block.kind))
            });
            let (id, actions) = match there.and_then(|there| there.id.parse().ok()) {
                Some(there) => over(project, BlockId(there), block).ok_or_else(gone)?,
                None => add(owner, first_layer(project, owner), instrument.then_some(0))?,
            };
            (id, None, actions)
        }
        Place::Before(by) | Place::After(by) => {
            let past = usize::from(matches!(place, Place::After(_)));
            let (owner, layer, next) = project.effects.block(by.0).ok_or_else(gone)?;
            let at = project
                .effects
                .chain(owner)
                .and_then(|chain| chain.lanes.iter().find(|lane| lane.name == layer))
                .and_then(|lane| lane.blocks.iter().position(|block| block.id == next.id));
            let (id, actions) = add(owner, layer.to_owned(), at.map(|at| (at + past) as u32))?;
            (id, None, actions)
        }
        Place::Over(by) => {
            let (id, actions) = over(project, by, block).ok_or_else(gone)?;
            (id, None, actions)
        }
        Place::NewTrack => {
            let track = project.next_track();
            let made = TrackAction::AddTrack {
                track: Track::new(track, name),
            };
            let owner = Owner::Track(track);
            let (id, chain) = add(owner, first_layer(project, owner), None)?;
            let mut actions = vec![made.into()];
            actions.extend(chain);
            if instrument {
                let input = Input::Midi {
                    device: None,
                    channel: None,
                };
                let played = [
                    MixerAction::SetInput {
                        id: track,
                        input: Some(input),
                        port: None,
                    },
                    MixerAction::SetMonitoring {
                        id: track,
                        monitoring: Monitoring::On,
                    },
                    MixerAction::SetRecordArm { id: track, armed: true },
                ];
                actions.extend(played.map(ProjectAction::Mixer));
            }
            (id, Some(track), actions)
        }
    };
    Ok(Placed {
        block: id,
        track,
        edit: Edit::Together(effect_keying::loaded(project, actions)),
    })
}

/// `block` where `by` is, keeping its number, its module and whether it's
/// off: its chain put in whole, so what went with the one before, its
/// envelopes, goes by the project's own rule.
fn over(project: &ProjectState, by: BlockId, block: Block) -> Option<(BlockId, Vec<ProjectAction>)> {
    let (owner, ..) = project.effects.block(by.0)?;
    let mut chain = project.effects.chain(owner)?.clone();
    let there = chain
        .lanes
        .iter_mut()
        .flat_map(|lane| &mut lane.blocks)
        .find(|block| block.id == by.0.to_string())?;
    *there = Block {
        id: there.id.clone(),
        module: there.module.clone(),
        phase: there.phase,
        bypass: there.bypass,
        ..block
    };
    Some((by, vec![effects(owner, ChainAction::ReplaceChain { chain })]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use signal::BlockKind;

    const VOCAL: TrackId = TrackId(1);

    fn block(kind: &str) -> Block {
        Block::new("", BlockKind::Signal(kind.into()))
    }

    fn after(project: &ProjectState, kind: &str, at: Place) -> (ProjectState, Placed) {
        let placed = place(project, block(kind), "Picked", at, &BlockKind::is_instrument).unwrap();
        let Edit::Together(actions) = &placed.edit else {
            panic!("one step")
        };
        (project.apply_all(actions).unwrap(), placed)
    }

    fn on(project: &ProjectState, track: TrackId) -> Vec<(String, String)> {
        let chain = project.effects.chain(Owner::Track(track)).unwrap();
        let blocks = chain.lanes.iter().flat_map(|lane| &lane.blocks);
        blocks.map(|block| (block.id.clone(), block.kind.processor().id)).collect()
    }

    fn kinds(project: &ProjectState, track: TrackId) -> Vec<String> {
        on(project, track).into_iter().map(|(_, kind)| kind).collect()
    }

    /// A vocal with an EQ then a compressor.
    fn song() -> ProjectState {
        let song = ProjectState::from_parts([Track::new(VOCAL, "Vocal")], []);
        let (song, _) = after(&song, "eq", Place::On(Owner::Track(VOCAL)));
        after(&song, "comp", Place::On(Owner::Track(VOCAL))).0
    }

    fn numbered(project: &ProjectState, at: usize) -> BlockId {
        BlockId(on(project, VOCAL)[at].0.parse().unwrap())
    }

    #[test]
    fn an_effect_goes_last_in_a_gap_or_in_anothers_place() {
        let song = song();
        assert_eq!(kinds(&song, VOCAL), ["eq", "comp"]);
        let comp = numbered(&song, 1);
        let (next, _) = after(&song, "gate", Place::Before(comp));
        assert_eq!(kinds(&next, VOCAL), ["eq", "gate", "comp"]);
        let (next, _) = after(&song, "gate", Place::After(comp));
        assert_eq!(kinds(&next, VOCAL), ["eq", "comp", "gate"]);
        let (next, placed) = after(&song, "limiter", Place::Over(comp));
        assert_eq!(kinds(&next, VOCAL), ["eq", "limiter"]);
        assert_eq!((placed.block, numbered(&next, 1)), (comp, comp), "it keeps its number");
    }

    #[test]
    fn an_instrument_is_first_and_the_only_one() {
        let (song, _) = after(&song(), "synth", Place::On(Owner::Track(VOCAL)));
        assert_eq!(kinds(&song, VOCAL), ["synth", "eq", "comp"]);
        let (song, _) = after(&song, "sampler", Place::On(Owner::Track(VOCAL)));
        assert_eq!(kinds(&song, VOCAL), ["sampler", "eq", "comp"]);
        let refused = place(&song, block("synth"), "", Place::On(Owner::Master), &BlockKind::is_instrument);
        assert!(refused.unwrap_err().contains("goes on a track"));
    }

    #[test]
    fn a_new_track_has_its_name_and_an_instruments_is_armed() {
        let (song, placed) = after(&song(), "synth", Place::NewTrack);
        let track = placed.track.unwrap();
        assert_eq!(song.tracks.get(track).unwrap().name, "Picked");
        assert_eq!(kinds(&song, track), ["synth"]);
        let strip = song.mixer.strip(track);
        assert!(strip.armed && strip.monitoring == Monitoring::On);
        let (song, placed) = after(&song, "reverb", Place::NewTrack);
        assert!(!song.mixer.strip(placed.track.unwrap()).armed);
    }

    #[test]
    fn what_it_goes_by_may_be_gone() {
        let gone = place(&song(), block("eq"), "", Place::Before(BlockId(999)), &BlockKind::is_instrument);
        assert!(gone.unwrap_err().contains("isn't there"));
    }
}
