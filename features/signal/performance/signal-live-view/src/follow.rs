//! The rig playing brought from one state of the profile to another: what an
//! undo, a redo or a whole new chain changed, told to the rig. A value or a
//! bypass is set as a knob's turn is; blocks added, moved or swapped need
//! their patch built again ([`LiveRig::replace_patch`], faded in).

use signal::{Block, Chain};
use signal_performance::{LiveRig, Profile, RigError, patch_id};

/// One thing to tell the rig.
#[derive(Clone, Debug, PartialEq)]
pub enum Tell {
    Set {
        patch: String,
        block: String,
        parameter: String,
        value: f64,
    },
    Bypass {
        patch: String,
        block: String,
        bypass: bool,
    },
    /// The patch built again as this chain.
    Build {
        patch: String,
        chain: Box<Chain>,
    },
}

impl Tell {
    /// The patch it's for.
    #[must_use]
    pub fn patch(&self) -> &str {
        match self {
            Tell::Set { patch, .. } | Tell::Bypass { patch, .. } | Tell::Build { patch, .. } => patch,
        }
    }
}

/// What changed in the sound from `was` to `now`, for the patches both
/// have. One only `now` has isn't on the rig: the host makes the rig again.
/// `rest` is where a block's parameter rests, for a value `now` doesn't hold.
#[must_use]
pub fn changes(was: &Profile, now: &Profile, rest: &dyn Fn(&Block, &str) -> Option<f64>) -> Vec<Tell> {
    let before: Vec<(String, &Chain)> = chains(was).collect();
    chains(now)
        .filter_map(|(id, chain)| Some((before.iter().find(|(each, _)| *each == id)?.1, id, chain)))
        .flat_map(|(was, id, chain)| chain_changes(&id, was, chain, rest))
        .collect()
}

/// Where parameter `key` of `block` rests on `rig`.
#[must_use]
pub fn rest_of(rig: &dyn LiveRig, block: &Block, key: &str) -> Option<f64> {
    let parameters = rig.parameters_of(block)?;
    parameters
        .iter()
        .find(|parameter| signal::parameter_key(&parameter.id) == key)
        .map(|parameter| parameter.default)
}

/// Tell `rig` every one of `tells`, in order.
///
/// # Errors
///
/// The first patch the rig couldn't build; the rest are still told.
pub fn tell(rig: &dyn LiveRig, tells: Vec<Tell>) -> Result<(), RigError> {
    let mut refused = Ok(());
    for each in tells {
        match each {
            Tell::Set {
                patch,
                block,
                parameter,
                value,
            } => {
                rig.set(&patch, &block, &parameter, value);
            }
            Tell::Bypass { patch, block, bypass } => {
                rig.bypass(&patch, &block, bypass);
            }
            Tell::Build { patch, chain } => match rig.replace_patch(&patch, &chain) {
                // A patch new to the profile: it's on the rig once that's made again.
                Ok(()) | Err(RigError::NoPatch { .. }) => {}
                Err(why) => refused = refused.and(Err(why)),
            },
        }
    }
    refused
}

/// Every patch's chain in `profile`, by the rig's id for it.
pub(crate) fn chains(profile: &Profile) -> impl Iterator<Item = (String, &Chain)> {
    profile.stacks.iter().flat_map(|stack| {
        stack
            .patches
            .iter()
            .map(move |patch| (patch_id(&stack.id.0, &patch.id.0), &patch.chain))
    })
}

pub(crate) fn chain_changes(patch: &str, was: &Chain, now: &Chain, rest: &dyn Fn(&Block, &str) -> Option<f64>) -> Vec<Tell> {
    if was == now {
        return Vec::new();
    }
    let build = || {
        vec![Tell::Build {
            patch: patch.to_owned(),
            chain: Box::new(now.clone()),
        }]
    };
    if built(was) != built(now) {
        return build();
    }
    let mut tells = Vec::new();
    for (was, now) in blocks(was).zip(blocks(now)) {
        let set = |key: &String, value: f64| Tell::Set {
            patch: patch.to_owned(),
            block: now.id.clone(),
            parameter: key.clone(),
            value,
        };
        for key in was.params.keys().filter(|key| !now.params.contains_key(*key)) {
            match rest(now, key) {
                Some(value) => tells.push(set(key, value)),
                None => return build(),
            }
        }
        tells.extend(
            now.params
                .iter()
                .filter(|(key, value)| was.params.get(*key) != Some(value))
                .map(|(key, value)| set(key, *value)),
        );
        if was.bypass != now.bypass {
            tells.push(Tell::Bypass {
                patch: patch.to_owned(),
                block: now.id.clone(),
                bypass: now.bypass,
            });
        }
    }
    tells
}

fn blocks(chain: &Chain) -> impl Iterator<Item = &Block> {
    chain.lanes.iter().flat_map(|lane| &lane.blocks)
}

/// `chain` as what has to be built for it: without what the rig can be told
/// while it plays, and without what is only on screen.
fn built(chain: &Chain) -> Chain {
    let mut chain = Chain {
        name: String::new(),
        macros: Vec::new(),
        ..chain.clone()
    };
    for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        block.params.clear();
        block.bypass = false;
        block.face = None;
        block.name = String::new();
        block.module = None;
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;
    use signal_performance_fake::FakeRig;

    /// The guitar rig, and it with its playing patch's chain as `change` leaves it.
    fn pair(change: impl FnOnce(&mut Chain)) -> (Profile, Profile) {
        let was = signal_performance::worship_guitar("/made/up/captures");
        let mut now = was.clone();
        change(&mut now.playing_patch_mut().expect("a patch playing").chain);
        (was, now)
    }

    /// No parameter's rest is known.
    fn unknown(_: &Block, _: &str) -> Option<f64> {
        None
    }

    #[test]
    fn a_knob_and_a_bypass_are_told_as_they_are_turned() {
        let (was, now) = pair(|chain| {
            let block = &mut chain.lanes[0].blocks[0];
            block.params.insert("made-up".into(), 3.0);
            block.bypass = !block.bypass;
            block.face = Some("another".into());
        });
        let block = &now.playing_patch().chain.lanes[0].blocks[0];
        let (patch, id) = (now.playing_id(), block.id.clone());
        assert_eq!(
            changes(&was, &now, &unknown),
            [
                Tell::Set {
                    patch: patch.clone(),
                    block: id.clone(),
                    parameter: "made-up".into(),
                    value: 3.0
                },
                Tell::Bypass {
                    patch: patch.clone(),
                    block: id,
                    bypass: block.bypass
                },
            ]
        );
        assert!(
            matches!(&changes(&now, &was, &unknown)[..], [Tell::Build { .. }]),
            "back to a rest nobody knows"
        );
        let back = changes(&now, &was, &|_, key| (key == "made-up").then_some(1.5));
        assert!(
            matches!(&back[..], [Tell::Set { value, .. }, Tell::Bypass { .. }] if *value == 1.5),
            "back to its rest: {back:?}"
        );
        assert!(changes(&was, &was, &unknown).is_empty());
    }

    #[test]
    fn a_look_alone_tells_the_rig_nothing() {
        let (was, now) = pair(|chain| {
            chain.lanes[0].blocks[0].face = Some("another".into());
            chain.lanes[0].blocks[0].name = "Mine".into();
        });
        assert_ne!(was, now);
        assert!(changes(&was, &now, &unknown).is_empty());
    }

    #[test]
    fn a_block_gone_builds_that_patch_again_and_only_that() {
        let (was, now) = pair(|chain| drop(chain.lanes[0].blocks.remove(0)));
        let rig = FakeRig::new(&was.rig_patches());
        let gone = was.playing_patch().chain.lanes[0].blocks[0].id.clone();
        assert!(rig.bypassed(&was.playing_id(), &gone).is_some());
        let tells = changes(&was, &now, &unknown);
        assert_eq!(tells.len(), 1);
        tell(&rig, tells).expect("built");
        assert_eq!(rig.bypassed(&was.playing_id(), &gone), None, "gone from the rig");
        tell(&rig, changes(&now, &was, &unknown)).expect("built");
        assert!(rig.bypassed(&was.playing_id(), &gone).is_some(), "and back");
    }

    #[test]
    fn a_capture_swapped_builds_the_patch() {
        let (was, now) = pair(|chain| chain.lanes[0].blocks[0].state = Some("/made/up/other.nam".into()));
        assert!(matches!(&changes(&was, &now, &unknown)[..], [Tell::Build { .. }]));
    }
}
