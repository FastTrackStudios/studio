//! Blocks that take their state while they play, and which patches have
//! theirs loaded.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering::Relaxed},
};

use audio::Audio;
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use signal::{Block, Chain};

use super::notes::{Played, down, up};
use crate::patches::{Loads, MadeBlock, MakeBlock, Making};

/// A steady level, its state's, while a key is held.
struct Level {
    level: Arc<AtomicU32>,
    held: bool,
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Processor for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn ports(&self) -> &[Port] {
        PORTS
    }
    fn process(&mut self, _: &time::Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(midi), Some(output)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for event in midi.as_slice() {
            self.held = event.started_note().is_some();
        }
        let level = if self.held { f32::from_bits(self.level.load(Relaxed)) } else { 0.0 };
        output.channels_mut().for_each(|channel| channel.fill(level));
    }
}

/// What every block was given, in order: its id and its state.
#[derive(Clone, Default)]
struct Given(Arc<Mutex<Vec<(String, Option<String>)>>>);

impl Given {
    fn take(&self) -> Vec<(String, Option<String>)> {
        std::mem::take(&mut *self.0.lock().expect("the log"))
    }

    /// Makes [`Level`]s. One takes any state that's a number, or none.
    fn make(&self) -> MakeBlock {
        let given = self.clone();
        Arc::new(move |block: &Block, making: Making| {
            let level = Arc::new(AtomicU32::new(0));
            let (set, given, id) = (level.clone(), given.clone(), block.id.clone());
            let take = move |state: Option<&str>| {
                let level = state.map_or(Ok(0.0), str::parse::<f32>);
                if let Ok(level) = level {
                    set.store(level.to_bits(), Relaxed);
                    given.0.lock().expect("the log").push((id.clone(), state.map(str::to_owned)));
                }
                level.is_ok()
            };
            if !making.far {
                take(block.state.as_deref());
            }
            Ok(MadeBlock {
                processor: Box::new(Level { level, held: false }),
                parameters: Box::new(|_| None),
                most_latency: 0,
                collect: Box::new(|| {}),
                state: Some(Box::new(take)),
            })
        })
    }
}

fn level(id: &str, state: &str) -> Chain {
    let mut block = Block::signal(id, "layers");
    block.state = Some(state.into());
    Chain::serial("patch", vec![block])
}

fn rig(given: &Given, loads: Loads, ids: &[&str]) -> Played {
    let patches = ids.iter().map(|id| ((*id).to_owned(), level(id, "0.5"))).collect();
    Played::made_by(given.make(), loads, patches)
}

#[test]
fn a_new_state_is_heard_in_the_key_thats_down() {
    let given = Given::default();
    let mut played = rig(&given, Loads::All, &["a"]);
    assert_eq!(played.hear(&[down(60)]), 0.5);
    assert_eq!(played.control.replace_patch("a", &level("a", "0.25")), Ok(()));
    assert_eq!(played.hear(&[]), 0.25, "the same key, nothing cut");
    assert_eq!(played.control.now().patches[0].1, level("a", "0.25"), "and it's what the patch is");
    assert_eq!(played.hear(&[up(60)]), 0.0);
}

/// Anything else changed with it, and the patch is made again: the key goes
/// on in the one it was struck in.
#[test]
fn a_state_that_isnt_all_that_changed_makes_the_patch_again() {
    let given = Given::default();
    let mut played = rig(&given, Loads::All, &["a"]);
    assert_eq!(played.hear(&[down(60)]), 0.5);
    let mut other = level("a", "0.25");
    other.lanes[0].gain_db = 0.5;
    assert_eq!(played.control.replace_patch("a", &other), Ok(()));
    assert_eq!(played.later(), 0.5);
}

#[test]
fn a_state_it_cant_follow_leaves_it_as_it_was_until_its_made_again() {
    let given = Given::default();
    let mut played = rig(&given, Loads::All, &["a"]);
    played.hear(&[down(60)]);
    assert_eq!(played.control.replace_patch("a", &level("a", "loud")), Ok(()));
    assert_eq!(played.later(), 0.5, "the old one rings on");
}

fn states(given: &[(String, Option<String>)]) -> Vec<(&str, bool)> {
    given.iter().map(|(id, state)| (id.as_str(), state.is_some())).collect()
}

#[test]
fn only_the_patches_a_step_away_and_the_one_ringing_on_are_loaded() {
    let given = Given::default();
    let mut played = rig(&given, Loads::Near, &["a", "b", "c", "d", "e"]);
    assert_eq!(states(&given.take()), [("a", true), ("b", true)]);

    assert!(played.control.play("d"));
    assert_eq!(
        states(&given.take()),
        [("b", false), ("c", true), ("d", true), ("e", true)],
        "`a` rings on"
    );
    assert_eq!(played.hear(&[down(60)]), 0.5);
    assert!(played.control.play("d"));
    assert_eq!(given.take(), [], "it's playing already");

    // One changed while it's far has the new state when it comes near.
    assert_eq!(played.control.replace_patch("b", &level("b", "0.25")), Ok(()));
    assert_eq!(given.take(), []);
    assert!(played.control.play("b"));
    let now = given.take();
    assert_eq!(states(&now), [("b", true), ("e", false)], "`a` and `c` are beside it, `d` rings on");
    assert_eq!(now[0].1.as_deref(), Some("0.25"));
}

/// Made again while it's far, it isn't loaded either.
#[test]
fn a_far_patch_made_again_waits_too() {
    let given = Given::default();
    let played = rig(&given, Loads::Near, &["a", "b", "c", "d"]);
    given.take();
    let mut other = level("d", "0.25");
    other.lanes[0].gain_db = 0.5;
    assert_eq!(played.control.replace_patch("d", &other), Ok(()));
    assert_eq!(given.take(), []);
    assert!(played.control.play("c"));
    assert_eq!(states(&given.take()), [("c", true), ("d", true)]);
}
