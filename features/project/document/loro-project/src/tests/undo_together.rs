//! Two people undoing and redoing among each other's edits: the project is
//! always what the steps still in force make it.
//!
//! The rule, as the model here has it: a field belongs to whoever changed
//! it last. Undo and redo change what is still as your step left it, leave
//! the rest, and say so.

use std::collections::BTreeMap;

use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use item::{Item, ItemAction, ItemId};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, ProjectError, ProjectRefusal, ProjectState, Skipped};
use track::{Track, TrackAction, TrackId};

use crate::LoroProject;

const UNDO: ProjectAction = ProjectAction::History(HistoryAction::Undo);
const REDO: ProjectAction = ProjectAction::History(HistoryAction::Redo);

fn track(id: u64) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), format!("Track {id}")),
    }
    .into()
}

fn pair(tracks: u64) -> [LoroProject; 2] {
    let mut made = LoroProject::new(100);
    made.execute_all(&(1..=tracks).map(track).collect::<Vec<_>>()).unwrap();
    [1, 2].map(|peer| LoroProject::restore(peer, &[made.snapshot()]).unwrap())
}

fn meet(pair: &mut [LoroProject; 2]) -> ProjectState {
    for (from, to) in [(0, 1), (1, 0)] {
        let update = pair[from].missing_from(&pair[to].version());
        pair[to].receive(&[update]).unwrap();
    }
    assert_eq!(pair[0].state(), pair[1].state());
    pair[0].state()
}

/// A track's level, pan or height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Field(u64, usize);

impl Field {
    /// The `n`th value it's ever set to: no two alike.
    fn set(self, n: u32) -> ProjectAction {
        let id = TrackId(self.0);
        match self.1 {
            0 => MixerAction::SetVolume {
                id: id.into(),
                gain: value(n),
            }
            .into(),
            1 => MixerAction::SetPan {
                id: id.into(),
                pan: value(n),
            }
            .into(),
            _ => TrackAction::RenameTrack {
                id,
                name: format!("Name {n}"),
            }
            .into(),
        }
    }

    fn is(self, state: &ProjectState, write: Option<&Write>) -> bool {
        let id = TrackId(self.0);
        let track = state.tracks.get(id).expect("nobody takes one away");
        match (self.1, write.map(|write| write.number)) {
            (0, None) => state.mixer.strip(id).gain == 1.0,
            (0, Some(n)) => state.mixer.strip(id).gain == value(n),
            (1, None) => state.mixer.strip(id).pan == 0.0,
            (1, Some(n)) => state.mixer.strip(id).pan == value(n),
            (_, None) => track.name == format!("Track {}", self.0),
            (_, Some(n)) => track.name == format!("Name {n}"),
        }
    }
}

fn value(n: u32) -> f64 {
    0.01 + f64::from(n) / 100_000.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Write {
    who: usize,
    number: u32,
}

/// What a step wrote, or, undone, what it left on top as it was taken back.
type Step = Vec<(Field, Write, Option<Write>)>;

#[derive(Default)]
struct Model {
    /// Each field's writes still in force, the last on top.
    fields: BTreeMap<Field, Vec<Write>>,
    undo: [Vec<Step>; 2],
    redo: [Vec<Step>; 2],
}

enum Says {
    Nothing,
    Done,
    Partly,
    Passed,
}

impl Model {
    fn write(&mut self, who: usize, fields: &[Field], number: u32) {
        let mut step = Vec::new();
        for (at, field) in fields.iter().enumerate() {
            let write = Write {
                who,
                number: number + at as u32,
            };
            self.fields.entry(*field).or_default().push(write);
            step.push((*field, write, None));
        }
        self.undo[who].push(step);
        self.redo[who].clear();
    }

    fn step(&mut self, who: usize, is_undo: bool) -> Says {
        let stack = if is_undo { &mut self.undo } else { &mut self.redo };
        let Some(step) = stack[who].pop() else { return Says::Nothing };
        let whole = step.len();
        let mut done = Vec::new();
        for (field, write, left) in step {
            let writes = self.fields.entry(field).or_default();
            if is_undo && writes.last() == Some(&write) {
                writes.pop();
                done.push((field, write, writes.last().copied()));
            } else if !is_undo && writes.last().copied() == left {
                writes.push(write);
                done.push((field, write, None));
            }
        }
        let says = match done.len() {
            0 => return Says::Passed,
            some if some < whole => Says::Partly,
            _ => Says::Done,
        };
        let other = if is_undo { &mut self.redo } else { &mut self.undo };
        other[who].push(done);
        says
    }

    fn check(&self, state: &ProjectState, tracks: u64, when: &str) {
        for field in (1..=tracks).flat_map(|track| (0..3).map(move |kind| Field(track, kind))) {
            let write = self.fields.get(&field).and_then(|writes| writes.last());
            assert!(field.is(state, write), "{when}: {field:?} should be {write:?}");
        }
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Six hundred turns a seed: each an edit of one to three fields at once,
/// an undo or a redo, by either, connected; and now and then both apart for
/// a while on tracks of their own, one coming back as a window opened
/// again. After every turn: both the same, and as the steps in force say.
#[test]
fn undo_and_redo_of_two_people_leave_exactly_the_steps_in_force() {
    const TRACKS: u64 = 4;
    let seeds = std::env::var("SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .map_or(1..=12, |seed: u64| seed..=seed);
    for seed in seeds {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut copies = pair(TRACKS);
        let mut model = Model::default();
        let mut number = 1;
        let mut said = [0; 4];
        for turn in 0..600 {
            let when = format!("SEED={seed}, turn {turn}");
            let who = random.below(2);
            match random.below(12) {
                0..=5 => {
                    let mut fields: Vec<Field> = (0..=random.below(3))
                        .map(|_| Field(1 + random.below(2) as u64, random.below(3)))
                        .collect();
                    fields.sort_unstable();
                    fields.dedup();
                    let actions: Vec<_> = fields.iter().enumerate().map(|(at, field)| field.set(number + at as u32)).collect();
                    copies[who].execute_all(&actions).expect("an edit");
                    model.write(who, &fields, number);
                    number += 3;
                }
                6..=10 => {
                    let is_undo = random.below(3) < 2;
                    let done = copies[who].execute_all(&[if is_undo { UNDO } else { REDO }]);
                    let skipped = copies[who].skipped();
                    match model.step(who, is_undo) {
                        Says::Nothing => {
                            said[0] += 1;
                            let nothing = if is_undo {
                                ProjectRefusal::NothingToUndo
                            } else {
                                ProjectRefusal::NothingToRedo
                            };
                            assert_eq!(done, Err(ProjectError::Project(nothing)), "{when}");
                        }
                        Says::Passed => {
                            said[1] += 1;
                            let by = 2 - who as u64;
                            assert_eq!(done, Err(ProjectError::Project(ProjectRefusal::Overwritten { by })), "{when}");
                        }
                        Says::Partly => {
                            said[2] += 1;
                            done.expect("some of it");
                            assert!(skipped.is_some_and(|skipped| !skipped.what.is_empty()), "{when}");
                        }
                        Says::Done => {
                            said[3] += 1;
                            done.expect("all of it");
                            assert_eq!(skipped, None, "{when}");
                        }
                    }
                }
                _ => {
                    // Apart, each on a track of their own.
                    for _ in 0..4 {
                        let who = random.below(2);
                        let field = Field(3 + who as u64, random.below(3));
                        copies[who].execute_all(&[field.set(number)]).expect("an edit apart");
                        model.write(who, &[field], number);
                        number += 3;
                    }
                }
            }
            let state = meet(&mut copies);
            model.check(&state, TRACKS, &when);
        }
        assert!(said.iter().all(|times| *times > 0), "SEED={seed}: every answer was given: {said:?}");
        // Loro's own check of its state against its log, and a copy read
        // back from what's kept.
        for copy in &copies {
            copy.doc.check_state_correctness_slow();
            let again = LoroProject::restore(9, &[copy.snapshot()]).expect("our own document");
            assert_eq!(again.state(), copy.state());
        }
    }
}

#[test]
fn what_an_undo_leaves_is_named_with_whose_it_is() {
    let mut copies = pair(2);
    copies[0]
        .execute_all(&[Field(1, 0).set(1), Field(1, 1).set(2), Field(2, 0).set(3)])
        .unwrap();
    meet(&mut copies);
    copies[1].execute_all(&[Field(1, 0).set(4)]).unwrap();
    meet(&mut copies);
    copies[0].execute_all(&[UNDO]).unwrap();
    let skipped = Skipped {
        by: 2,
        what: vec!["Track 1 volume".into()],
    };
    assert_eq!(copies[0].skipped(), Some(skipped));
    let state = meet(&mut copies);
    assert!(Field(1, 0).is(&state, Some(&Write { who: 1, number: 4 })));
    assert!(Field(1, 1).is(&state, None) && Field(2, 0).is(&state, None));
    copies[0].execute_all(&[REDO]).unwrap();
    assert_eq!(copies[0].skipped(), None, "it does again what it took back");
}

/// Their work on what your step made: a track inside it, an effect's
/// parameter ridden. Refused, with nothing changed and nothing popped, and
/// it works once theirs is gone.
#[test]
fn an_undo_that_would_take_out_what_someone_else_works_on_is_refused() {
    let inside: ProjectAction = TrackAction::AddTrack {
        track: Track {
            parent: Some(TrackId(5)),
            ..Track::new(TrackId(6), "Inside")
        },
    }
    .into();
    let ride: ProjectAction = AutomationAction::AddEnvelope {
        envelope: Envelope::new(EnvelopeId(1), Target::Volume(TrackId(5))),
    }
    .into();
    let item: ProjectAction = ItemAction::AddItem {
        item: Item::new(ItemId(1), TrackId(5), "audio", 0.0, 1.0),
    }
    .into();
    for theirs in [inside, ride, item] {
        let mut copies = pair(1);
        copies[0].execute_all(&[track(5)]).unwrap();
        meet(&mut copies);
        copies[1].execute_all(std::slice::from_ref(&theirs)).unwrap();
        let before = meet(&mut copies);
        let refused = copies[0].execute_all(&[UNDO]);
        assert!(
            matches!(
                refused,
                Err(ProjectError::Project(
                    ProjectRefusal::StepInUse { by: 2 } | ProjectRefusal::TrackInUse { by: 2, .. }
                ))
            ),
            "{theirs:?}: {refused:?}"
        );
        assert_eq!(meet(&mut copies), before);
        copies[1].execute_all(&[UNDO]).unwrap();
        meet(&mut copies);
        copies[0].execute_all(&[UNDO]).unwrap();
        assert!(meet(&mut copies).tracks.get(TrackId(5)).is_none(), "{theirs:?}");
    }
}

#[test]
fn an_effect_somebody_else_has_set_is_not_undone_away() {
    use effect_chains::{EffectsAction, Owner};
    let effects = |action| -> ProjectAction {
        EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action,
        }
        .into()
    };
    let mut copies = pair(1);
    let block = signal::Block::new("7", signal::BlockKind::Signal("eq".into()));
    copies[0]
        .execute_all(&[effects(signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        })])
        .unwrap();
    meet(&mut copies);
    copies[1]
        .execute_all(&[effects(signal::ChainAction::BypassBlock {
            layer: signal::MAIN.into(),
            block: "7".into(),
            bypass: true,
        })])
        .unwrap();
    let before = meet(&mut copies);
    assert_eq!(
        copies[0].execute_all(&[UNDO]),
        Err(ProjectError::Project(ProjectRefusal::StepInUse { by: 2 }))
    );
    assert_eq!(meet(&mut copies), before);
}
