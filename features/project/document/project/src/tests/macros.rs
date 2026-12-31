//! A macro turned on one track that moves another's effect and a fader, in
//! one step.

extern crate std;
use std::{vec, vec::Vec};

use effect_chains::{EffectsAction, EffectsError, Owner};
use mixer::{MixerAction, MixerError, StripId};
use parameters::{Normalized, strip};
use signal::{Block, ChainAction, MAIN, Macro, MacroTarget, Middle, SignalError};
use track::{Track, TrackId};

use crate::{ProjectAction, ProjectError, ProjectState, Undo};

/// The folder that has the macro, and the two tracks it reaches.
const KICK: Owner = Owner::Track(TrackId(1));
const IN: TrackId = TrackId(2);
const CRUSH: TrackId = TrackId(3);

fn half() -> Normalized {
    Normalized::new(0.5)
}

fn on_chain(owner: Owner, action: ChainAction) -> ProjectAction {
    EffectsAction { owner, action }.into()
}

fn turn(to: f64) -> ProjectAction {
    let action = ChainAction::SetMacro {
        name: "Punch".into(),
        value: Normalized::new(to),
    };
    on_chain(KICK, action)
}

/// The threshold of compressor `block` on Kick In: from 0 dB through -20 to
/// -40.
fn threshold(block: &str) -> MacroTarget {
    MacroTarget {
        lane: MAIN.into(),
        block: block.into(),
        param: "threshold".into(),
        min: 0.0,
        max: -40.0,
        on: Some(Owner::Track(IN).into()),
        middle: Some(Middle {
            knob: half(),
            value: -20.0,
        }),
        ..MacroTarget::default()
    }
}

/// Kick Crush's fader: from nothing through 0.5 to 1.
fn fader() -> MacroTarget {
    MacroTarget {
        param: strip::VOLUME.into(),
        min: 0.0,
        max: 1.0,
        on: Some(Owner::Track(CRUSH).into()),
        middle: Some(Middle { knob: half(), value: 0.5 }),
        ..MacroTarget::default()
    }
}

/// A kick's folder whose macro Punch, half up, moves `targets`: a compressor
/// (7) at -20 dB is on Kick In, and Kick Crush's fader is at 0.5.
fn kick(targets: Vec<MacroTarget>) -> ProjectState {
    let inside = |id: TrackId, name: &str| Track {
        parent: Some(TrackId(1)),
        ..Track::new(id, name)
    };
    let tracks = [Track::new(TrackId(1), "Kick"), inside(IN, "Kick In"), inside(CRUSH, "Kick Crush")];
    let comp = ChainAction::AddBlock {
        layer: MAIN.into(),
        block: Block::signal("7", "comp").param("threshold", -20.0),
        at: None,
    };
    let knob = Macro {
        name: "Punch".into(),
        value: half(),
        targets,
        ..Macro::default()
    };
    ProjectState::from_parts(tracks, [])
        .apply_all(&[
            on_chain(Owner::Track(IN), comp),
            volume(0.5),
            on_chain(KICK, ChainAction::PutMacro { knob, at: None }),
        ])
        .expect("it is made")
}

fn volume(gain: f64) -> ProjectAction {
    let id = StripId::from(CRUSH);
    MixerAction::SetVolume { id, gain }.into()
}

fn locked(locked: bool) -> ProjectAction {
    let id = StripId::from(CRUSH);
    MixerAction::SetVolumeLocked { id, locked, level: None }.into()
}

/// The compressor's threshold and Kick Crush's gain.
fn now(project: &ProjectState) -> (Option<f64>, f64) {
    let (owner, _, comp) = project.effects.block(7).expect("the compressor");
    assert_eq!(owner, Owner::Track(IN));
    (comp.params.get("threshold").copied(), project.mixer.strip(CRUSH).gain)
}

fn stands_at(project: &ProjectState) -> f64 {
    project.effects.chain(KICK).expect("it has a macro").macros[0].value.get()
}

#[test]
fn a_macro_moves_another_tracks_effect_and_a_fader() {
    let project = kick(vec![threshold("7"), fader()]);
    assert_eq!(now(&project), (Some(-20.0), 0.5), "nothing yet");
    let up = project.apply(&turn(1.0)).expect("it turns");
    assert_eq!((now(&up), stands_at(&up)), ((Some(-40.0), 1.0), 1.0));
    let down = up.apply(&turn(0.0)).expect("it turns");
    assert_eq!((now(&down), stands_at(&down)), ((Some(0.0), 0.0), 0.0));
    let back = down.apply(&turn(0.5)).expect("it turns");
    assert_eq!(back, project, "as if nobody had touched it");
}

/// Set by hand between two turns, each goes on from there.
#[test]
fn what_was_set_by_hand_on_the_other_track_isnt_jumped_from() {
    let project = kick(vec![threshold("7"), fader()]);
    let by_hand = ChainAction::SetBlockParameter {
        layer: MAIN.into(),
        block: "7".into(),
        parameter: "threshold".into(),
        value: -30.0,
    };
    let set = project
        .apply_all(&[turn(0.8), on_chain(Owner::Track(IN), by_hand), volume(0.25), turn(0.8)])
        .expect("all of it");
    assert_eq!(now(&set), (Some(-30.0), 0.25));
    let up = set.apply(&turn(1.0)).expect("it turns");
    assert_eq!(now(&up), (Some(-40.0), 1.0));
}

#[test]
fn a_locked_fader_stays_and_the_rest_moves() {
    let project = kick(vec![threshold("7"), fader()]).apply(&locked(true)).expect("locked");
    let up = project.apply(&turn(1.0)).expect("it moves the compressor");
    assert_eq!((now(&up), stands_at(&up)), ((Some(-40.0), 0.5), 1.0));
    // Unlocked, it goes on from where it was kept.
    let same = up.apply_all(&[locked(false), turn(1.0)]).expect("it turns");
    assert_eq!(now(&same), (Some(-40.0), 0.5));
    let down = same.apply(&turn(0.0)).expect("it turns");
    assert_eq!(now(&down), (Some(0.0), 0.0));
}

#[test]
fn a_macro_of_nothing_but_locked_faders_is_refused() {
    let project = kick(vec![fader()]).apply(&locked(true)).expect("locked");
    assert_eq!(project.apply(&turn(1.0)), Err(ProjectError::Mixer(MixerError::Locked)));
}

/// The document's history keeps a step for each action; that it is a step,
/// and is one action, is what the project itself has to say of it.
#[test]
fn everything_a_turn_sets_is_one_step() {
    let turned = turn(1.0);
    assert_eq!(turned.undo(), Undo::Step("Turn macro"));
    let project = kick(vec![threshold("7"), fader()]);
    let set = |project: &ProjectState| (now(project), stands_at(project));
    let (before, after) = (set(&project), set(&project.apply(&turned).expect("it turns")));
    assert!(before.0.0 != after.0.0 && before.0.1 != after.0.1 && before.1 != after.1);
}

#[test]
fn a_target_whose_effect_is_gone_is_left_alone() {
    let project = kick(vec![threshold("99"), threshold("7"), fader()]);
    let up = project.apply(&turn(1.0)).expect("the others turn");
    assert_eq!(now(&up), (Some(-40.0), 1.0));
    assert!(up.effects.block(99).is_none(), "and nothing is put there");
}

/// Taken out by hand: the macro lets go of it, and keeps the rest.
#[test]
fn an_effect_that_is_taken_out_leaves_its_macro_the_others() {
    let remove = ChainAction::RemoveBlock {
        layer: MAIN.into(),
        block: "7".into(),
    };
    let project = kick(vec![threshold("7"), fader()]);
    let without = project.apply(&on_chain(Owner::Track(IN), remove)).expect("taken out");
    let up = without.apply(&turn(1.0)).expect("the fader turns");
    assert_eq!(up.mixer.strip(CRUSH).gain, 1.0);
    assert_eq!(up.effects.chain(KICK).expect("there").macros[0].targets.len(), 1);
}

/// A macro may turn an effect of another track on and off.
#[test]
fn it_switches_another_tracks_effect() {
    let switch = MacroTarget {
        param: signal::BYPASS.into(),
        min: 1.0,
        max: 1.0,
        apart: true,
        middle: Some(Middle { knob: half(), value: 0.0 }),
        ..threshold("7")
    };
    let project = kick(vec![switch]);
    let is_off = |project: &ProjectState| project.effects.block(7).expect("there").2.bypass;
    let up = project.apply(&turn(0.6)).expect("it turns");
    assert_eq!((is_off(&project), is_off(&up)), (false, true));
    assert_eq!(up.apply(&turn(0.5)).expect("it turns back"), project);
}

#[test]
fn a_macro_that_isnt_there_is_refused() {
    let none = |owner: Owner, name: &str| {
        let action = ChainAction::SetMacro {
            name: name.into(),
            value: half(),
        };
        kick(Vec::new()).apply(&on_chain(owner, action))
    };
    let no_macro = SignalError::NoSuchMacro { name: "Weight".into() };
    assert_eq!(none(KICK, "Weight"), Err(ProjectError::Effects(no_macro.into())));
    let owner = Owner::Master;
    assert_eq!(
        none(owner, "Punch"),
        Err(ProjectError::Effects(EffectsError::NoSuchChain { owner }))
    );
}
