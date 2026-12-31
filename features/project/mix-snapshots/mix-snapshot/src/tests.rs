extern crate std;
use std::vec::Vec;

use effect_chains::old::{ChainSlots, EffectId, FxAction, Slot};
use mixer::MixerAction as M;
use routing::Tap;
use track::Track;

use super::{SnapshotAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn s(n: u64) -> SnapshotId {
    SnapshotId(n)
}

/// Drums (1) holds kick (2) and snare (3); bass (4) sends to a bus (5).
fn tracks() -> Tracks {
    let in_drums = |n| Track {
        parent: Some(t(1)),
        ..Track::new(t(n), "t")
    };
    Tracks::from_tracks([
        Track::new(t(1), "Drums"),
        in_drums(2),
        in_drums(3),
        Track::new(t(4), "Bass"),
        Track::new(t(5), "Bus"),
    ])
}

/// The mix a test changes and puts back.
#[derive(Debug, Clone, PartialEq)]
struct Song {
    tracks: Tracks,
    mixer: Mixer,
    routing: Routing,
    effects: EffectChains,
}

/// The song's effects as slots: what an old `FxAction` names its owner by.
fn slots() -> Vec<ChainSlots> {
    let eq = Slot {
        params: [ParamValue { index: 0, value: 0.25 }, ParamValue { index: 3, value: 0.5 }].to_vec(),
        state: Some("eq-state".into()),
        ..Slot::new(BlockId(1), EffectId::new("clap:fts.eq"), "EQ")
    };
    let comp = Slot::new(BlockId(2), EffectId::new("clap:fts.comp"), "Comp");
    let limiter = Slot::new(BlockId(3), EffectId::new("clap:fts.limit"), "Limit");
    [
        ChainSlots {
            chain: Chain::Track(t(2)),
            slots: [eq].to_vec(),
        },
        ChainSlots {
            chain: Chain::Track(t(4)),
            slots: [comp].to_vec(),
        },
        ChainSlots {
            chain: Chain::Master,
            slots: [limiter].to_vec(),
        },
    ]
    .to_vec()
}

/// An effect change written as the slot action it was, on the chains.
fn fx(action: FxAction) -> Change {
    Change::Effects(
        effect_chains::slots::effects_action(&effect_chains::slots::chains_of(&slots(), |_| true), &action).expect("the song's slots"),
    )
}

impl Song {
    fn new() -> Song {
        let tracks = tracks();
        let effects = effect_chains::slots::chains_of(&slots(), |_| true);
        let routing = Routing::from_parts(
            [Send::to_track(SendId(1), t(4), t(5)), Send::to_track(SendId(2), t(2), t(5))],
            [],
            &tracks,
        );
        let mut song = Song {
            tracks,
            mixer: Mixer::default(),
            routing,
            effects,
        };
        song.run(&[
            Change::Mixer(M::SetVolume {
                id: t(2).into(),
                gain: 0.5,
            }),
            Change::Mixer(M::SetPan {
                id: t(3).into(),
                pan: -0.5,
            }),
            Change::Mixer(M::SetVolume {
                id: StripId::MASTER,
                gain: 0.8,
            }),
        ]);
        song
    }

    fn mix(&self) -> Mix<'_> {
        Mix {
            tracks: &self.tracks,
            mixer: &self.mixer,
            routing: &self.routing,
            effects: &self.effects,
        }
    }

    /// Run changes as the project would: each through its own contract.
    fn run(&mut self, changes: &[Change]) {
        for change in changes {
            match change {
                Change::Mixer(action) => self.mixer = self.mixer.apply(&self.tracks, action).expect("allowed"),
                Change::Routing(action) => self.routing = self.routing.apply(&self.tracks, action).expect("allowed"),
                Change::Effects(action) => self.effects = self.effects.apply(action, |_| true).expect("allowed"),
            }
        }
    }

    fn snapshot(&self, roots: Option<&[u64]>, only: Option<&[Category]>) -> Snapshot {
        let roots: Option<BTreeSet<TrackId>> = roots.map(|roots| roots.iter().map(|n| t(*n)).collect());
        let only: Option<BTreeSet<Category>> = only.map(|only| only.iter().copied().collect());
        capture("A".into(), roots.as_ref(), only.as_ref(), self.mix())
    }

    fn recall(&mut self, snapshot: &Snapshot, only: Option<&[Category]>) -> Recall {
        let only: Option<BTreeSet<Category>> = only.map(|only| only.iter().copied().collect());
        let recall = recall(snapshot, only.as_ref(), self.mix());
        self.run(&recall.changes);
        recall
    }

    fn go_back(&mut self, snapshot: &Snapshot, only: Option<&[Category]>) -> Recall {
        let only: Option<BTreeSet<Category>> = only.map(|only| only.iter().copied().collect());
        let recall = go_back(snapshot, None, only.as_ref(), self.mix());
        self.run(&recall.changes);
        recall
    }

    /// Its sends as (number, from, to).
    fn sent(&self) -> Vec<(u64, u64, u64)> {
        let sends = self.routing.sends().iter();
        let mut sent: Vec<_> = sends
            .map(|send| (send.id.0, send.from.0, send.to_track_id().expect("a track").0))
            .collect();
        sent.sort_unstable();
        sent
    }
}

/// The send changes the tests of [`go_back`] are made of.
fn sending(id: u64, from: u64, to: u64) -> Change {
    let send = Send::to_track(SendId(id), t(from), t(to)).beside();
    Change::Routing(RoutingAction::AddSend { send })
}

fn unsent(id: u64) -> Change {
    Change::Routing(RoutingAction::RemoveSend { id: SendId(id) })
}

/// Whether two snapshots hold the same mix in what both keep (names and
/// parents aside).
fn same(a: &Snapshot, b: &Snapshot) -> bool {
    differences(a, b, None).is_empty() && a.scope == b.scope
}

/// Changes touching every category and every kind of thing.
fn scramble() -> Vec<Change> {
    [
        Change::Mixer(M::SetVolume {
            id: t(2).into(),
            gain: 2.0,
        }),
        Change::Mixer(M::SetPan {
            id: t(4).into(),
            pan: 0.75,
        }),
        Change::Mixer(M::SetWidth {
            id: t(3).into(),
            width: 0.0,
        }),
        Change::Mixer(M::SetMute {
            id: t(1).into(),
            muted: true,
        }),
        Change::Mixer(M::SetSolo { id: t(3), soloed: true }),
        Change::Mixer(M::SetPolarity {
            id: t(5).into(),
            inverted: true,
        }),
        Change::Mixer(M::SetVolume {
            id: StripId::MASTER,
            gain: 0.1,
        }),
        Change::Routing(RoutingAction::SetSendLevel { id: SendId(1), gain: 0.25 }),
        Change::Routing(RoutingAction::SetSendTap {
            id: SendId(1),
            tap: Tap::PreFx,
        }),
        Change::Routing(RoutingAction::RemoveSend { id: SendId(2) }),
        Change::Routing(RoutingAction::AddSend {
            send: Send::to_track(SendId(9), t(3), t(5)),
        }),
        fx(FxAction::SetParameter {
            id: BlockId(1),
            index: 0,
            value: 0.9,
        }),
        fx(FxAction::SetParameter {
            id: BlockId(1),
            index: 7,
            value: 0.1,
        }),
        fx(FxAction::SetEffectEnabled {
            id: BlockId(2),
            enabled: false,
        }),
        fx(FxAction::SetEffectState {
            id: BlockId(3),
            state: Some("other".into()),
        }),
    ]
    .to_vec()
}

// ── capture ───────────────────────────────────────────────────────────

#[test]
fn a_whole_snapshot_keeps_every_strip_send_and_effect_and_the_master() {
    let snapshot = Song::new().snapshot(None, None);
    assert_eq!(snapshot.scope, None);
    assert_eq!(snapshot.only, Category::all());
    assert_eq!(snapshot.master.expect("unscoped").gain, 0.8);
    assert_eq!(snapshot.strips.len(), 5);
    assert_eq!(snapshot.strips[&t(2)].gain, 0.5);
    assert_eq!(snapshot.sends.len(), 2);
    assert_eq!(
        snapshot.fx.keys().copied().collect::<Vec<_>>(),
        [BlockId(1), BlockId(2), BlockId(3)]
    );
    assert_eq!(snapshot.fx[&BlockId(1)].state.as_deref(), Some("eq-state"));
}

#[test]
fn a_scoped_snapshot_keeps_its_folders_and_whats_inside_and_not_the_master() {
    let snapshot = Song::new().snapshot(Some(&[1]), None);
    assert_eq!(snapshot.scope, Some([t(1), t(2), t(3)].into()));
    assert_eq!(snapshot.master, None);
    assert_eq!(snapshot.strips.keys().copied().collect::<Vec<_>>(), [t(1), t(2), t(3)]);
    assert_eq!(snapshot.sends.iter().map(|send| send.id).collect::<Vec<_>>(), [SendId(2)]);
    assert_eq!(snapshot.fx.keys().copied().collect::<Vec<_>>(), [BlockId(1)]);
}

#[test]
fn a_snapshot_keeps_only_its_categories() {
    let snapshot = Song::new().snapshot(None, Some(&[Category::Volume]));
    assert!(snapshot.sends.is_empty());
    assert!(snapshot.fx.is_empty());
    let none_given = Song::new().snapshot(None, Some(&[]));
    assert_eq!(none_given.only, Category::all(), "none is all, as the old `only`");
}

// ── recall ────────────────────────────────────────────────────────────

/// The brief's check: capture, change, recall: exactly what was kept is
/// back.
#[test]
fn capture_change_recall_restores_exactly_what_was_kept() {
    let mut song = Song::new();
    let kept = song.snapshot(None, None);
    song.run(&scramble());
    assert_ne!(song.snapshot(None, None), kept);
    let recall = song.recall(&kept, None);
    assert!(recall.missing.is_empty());
    assert_eq!(song.snapshot(None, None), kept);
    // A second recall has nothing left to do.
    assert!(super::recall(&kept, None, song.mix()).changes.is_empty());
}

/// Every subset of categories and scope: a recall of a snapshot restores
/// that subset and leaves everything else as the changes left it.
#[test]
fn a_recall_restores_its_subset_and_nothing_else() {
    let scopes: [Option<&[u64]>; 3] = [None, Some(&[1]), Some(&[4, 5])];
    for scope in scopes {
        for n in 0..(1u32 << Category::ALL.len()) {
            let only: Vec<Category> = Category::ALL
                .iter()
                .enumerate()
                .filter(|(bit, _)| n & (1 << bit) != 0)
                .map(|(_, category)| *category)
                .collect();
            if only.is_empty() {
                continue;
            }
            let mut song = Song::new();
            let kept = song.snapshot(scope, Some(&only));
            song.run(&scramble());
            let changed = song.clone();
            song.recall(&kept, None);
            // What was kept is back…
            assert!(same(&song.snapshot(scope, Some(&only)), &kept), "{scope:?} {only:?}");
            // …and what wasn't kept is as the changes left it.
            let rest: Vec<Category> = Category::ALL.iter().copied().filter(|category| !only.contains(category)).collect();
            // Loading a state clears an effect's values: FxState carries FxParams with it.
            let rest: Vec<Category> = rest
                .into_iter()
                .filter(|category| !(only.contains(&Category::FxState) && *category == Category::FxParams))
                .collect();
            if !rest.is_empty() {
                assert!(
                    same(&song.snapshot(scope, Some(&rest)), &changed.snapshot(scope, Some(&rest))),
                    "{scope:?} {only:?}"
                );
            }
            let outside: Option<&[u64]> = match scope {
                None => None,
                Some(&[1]) => Some(&[4, 5]),
                Some(_) => Some(&[1]),
            };
            if outside.is_some() {
                assert!(
                    same(&song.snapshot(outside, None), &changed.snapshot(outside, None)),
                    "outside {scope:?}"
                );
            }
        }
    }
}

#[test]
fn a_recall_can_be_narrowed_further() {
    let mut song = Song::new();
    let kept = song.snapshot(None, None);
    song.run(&scramble());
    song.recall(&kept, Some(&[Category::Volume]));
    assert_eq!(song.mixer.strip(t(2)).gain, 0.5, "volume back");
    assert_eq!(song.mixer.strip(t(4)).pan, 0.75, "pan left as it was");
    // Narrowed to something the snapshot doesn't keep: nothing to do.
    let volume_only = Song::new().snapshot(None, Some(&[Category::Volume]));
    let recall = recall(&volume_only, Some(&[Category::Pan].into()), song.mix());
    assert!(recall.changes.is_empty());
}

/// The trim, how a strip pans and how much of an effect is heard come back
/// with the level, the pan and the settings they're part of. An older
/// snapshot, without them, leaves them be.
#[test]
fn a_trim_a_pans_way_and_an_effects_mix_come_back() {
    let mut kept = Song::new().snapshot(None, None);
    let changed = || {
        let mut song = Song::new();
        song.run(&[
            Change::Mixer(M::SetTrim { id: t(2), db: 6.0 }),
            Change::Mixer(M::SetPanMode {
                id: t(3).into(),
                mode: Some(PanMode::DualPan),
            }),
            Change::Mixer(M::SetDualPan {
                id: t(3).into(),
                left: -0.2,
                right: 0.7,
            }),
            Change::Mixer(M::SetPanLaw {
                id: StripId::MASTER,
                law: Some(0.5),
            }),
            Change::Effects(EffectsAction {
                owner: Chain::Track(t(2)),
                action: ChainAction::SetBlockWet {
                    layer: signal::MAIN.into(),
                    block: "1".into(),
                    wet: 0.4,
                },
            }),
        ]);
        song
    };
    let mut song = changed();
    let differing = differences(&kept, &song.snapshot(None, None), None);
    let of: Vec<Category> = differing.iter().map(|one| one.category).collect();
    assert_eq!(of, [Category::Volume, Category::Pan, Category::Pan, Category::FxParams]);
    song.recall(&kept, None);
    assert_eq!(song.mixer, Song::new().mixer);
    assert_eq!(song.effects, Song::new().effects);

    for strip in kept.strips.values_mut().chain(kept.master.as_mut()) {
        (strip.trim, strip.panning) = (None, None);
    }
    for effect in kept.fx.values_mut() {
        (effect.processor, effect.wet) = (None, None);
    }
    let mut song = changed();
    let recall = song.recall(&kept, None);
    assert_eq!((recall.changes, song), (Vec::new(), changed()));
}

/// An effect made another keeps its number: the first's settings aren't
/// put on it.
#[test]
fn another_effect_in_ones_place_is_left_as_it_is() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[Change::Effects(EffectsAction {
        owner: Chain::Track(t(2)),
        action: ChainAction::ReplaceBlock {
            layer: signal::MAIN.into(),
            block: "1".into(),
            kind: signal::BlockKind::Signal("gate".into()),
            name: String::new(),
            state: None,
        },
    })]);
    let replaced = song.clone();
    let recall = song.recall(&kept, None);
    assert_eq!(recall.missing, [Missing::Effect(BlockId(1))]);
    assert_eq!(song, replaced);
}

/// A send that has a kept one's number now, from a track the snapshot
/// isn't about, stays; the kept one is put back beside it.
#[test]
fn a_recall_of_some_tracks_takes_off_no_others_send() {
    let kept = Song::new().snapshot(Some(&[4]), None);
    let mut song = Song::new();
    song.run(&[
        Change::Routing(RoutingAction::RemoveSend { id: SendId(1) }),
        Change::Routing(RoutingAction::AddSend {
            send: Send::to_track(SendId(1), t(3), t(5)),
        }),
    ]);
    song.recall(&kept, None);
    let sends: BTreeSet<(TrackId, Option<TrackId>)> = song.routing.sends().iter().map(|send| (send.from, send.to_track_id())).collect();
    assert_eq!(
        sends,
        [(t(2), Some(t(5))), (t(3), Some(t(5))), (t(4), Some(t(5)))].into(),
        "the bass's back, the snare's still there"
    );
    let again = song.recall(&kept, None);
    assert_eq!(again.changes, [], "and is there the next time");
}

#[test]
fn what_is_gone_is_named_not_made_again() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[fx(FxAction::RemoveEffect { id: BlockId(2) })]);
    song.tracks = song.tracks.apply(&track::TrackAction::RemoveTrack { id: t(3) }).expect("allowed");
    song.mixer = song.mixer.without_track(t(3));
    let recall = recall(&kept, None, song.mix());
    assert_eq!(recall.missing, [Missing::Track(t(3)), Missing::Effect(BlockId(2))]);
    assert!(!recall.changes.iter().any(|change| matches!(
        change,
        Change::Effects(EffectsAction {
            action: ChainAction::AddBlock { .. },
            ..
        })
    )));
}

/// A number is free once its effect is gone: the next one added has it.
/// An EQ's settings went on whatever came after it.
#[test]
fn an_effect_with_a_used_number_again_is_not_given_the_old_ones_settings() {
    let kept = Song::new().snapshot(None, None);
    let on = |track: u64, kind: signal::BlockKind| {
        let mut song = Song::new();
        song.run(&[
            fx(FxAction::RemoveEffect { id: BlockId(1) }),
            Change::Effects(EffectsAction {
                owner: Chain::Track(t(track)),
                action: ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: Block::new("1", kind),
                    at: None,
                },
            }),
        ]);
        song
    };
    let eq = Song::new().effects.block(1).expect("the EQ").2.kind.clone();
    // Another kind in its place, and an EQ somewhere else.
    for (track, kind) in [(2, signal::BlockKind::Signal("delay".into())), (3, eq)] {
        let mut song = on(track, kind);
        let changed = song.clone();
        assert_eq!(song.recall(&kept, None).missing, [Missing::Effect(BlockId(1))], "on track {track}");
        assert_eq!(song, changed, "the one on track {track} is left as it is");
        let back = song.go_back(&kept, None);
        assert_eq!(back.newer.effects, [BlockId(1)], "its rides belong to its current chain");
    }
}

/// One saved before snapshots said what an effect was is still put back.
#[test]
fn an_old_snapshots_effect_is_whichever_has_its_number_on_its_chain() {
    let mut song = Song::new();
    let mut kept = song.snapshot(None, None);
    for effect in kept.fx.values_mut() {
        (effect.processor, effect.wet) = (None, None);
    }
    let before = song.clone();
    song.run(&scramble());
    assert!(song.recall(&kept, None).missing.is_empty());
    assert_eq!(song.snapshot(None, None).fx, before.snapshot(None, None).fx);
}

// ── the snapshots and their actions ───────────────────────────────────

fn take(snapshots: &MixSnapshots, song: &Song, id: u64, name: &str) -> MixSnapshots {
    let action = TakeSnapshot {
        id: s(id),
        name: name.into(),
        scope: None,
        only: None,
        parent: None,
    };
    snapshots.apply(&action, song.mix()).expect("allowed").0
}

#[test]
fn take_a_snapshot_and_it_is_the_head() {
    let song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let snapshots = take(&snapshots, &song, 2, "Vocal up");
    assert_eq!(snapshots.head, Some(s(2)));
    assert_eq!(snapshots.get(s(2)).expect("there").parent, Some(s(1)), "taken from the head");
    assert_eq!(snapshots.all().map(|(id, _)| id).collect::<Vec<_>>(), [s(1), s(2)]);
    // A name taken again replaces it, in its place.
    let again = take(&snapshots, &song, 3, "Rough");
    assert_eq!(again.all().map(|(id, _)| id).collect::<Vec<_>>(), [s(3), s(2)]);
}

#[test]
fn taking_is_refused_on_a_used_id_an_empty_name_or_what_isnt_there() {
    let song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let refused = |action: SnapshotAction| snapshots.apply(&action, song.mix()).map(|_| ());
    let named = |id, name: &str| TakeSnapshot {
        id: s(id),
        name: name.into(),
        scope: None,
        only: None,
        parent: None,
    };
    assert_eq!(refused(named(1, "x")), Err(SnapshotError::SnapshotExists { id: s(1) }));
    assert_eq!(refused(named(2, " ")), Err(SnapshotError::EmptyName));
    assert_eq!(
        refused(TakeSnapshot {
            id: s(2),
            name: "x".into(),
            scope: Some([t(9)].into()),
            only: None,
            parent: None
        }),
        Err(SnapshotError::NoSuchTrack { track: t(9) })
    );
    let parent = TakeSnapshot {
        id: s(2),
        name: "x".into(),
        scope: None,
        only: None,
        parent: Some(s(7)),
    };
    assert_eq!(refused(parent), Err(SnapshotError::NoSuchSnapshot { id: s(7) }));
}

#[test]
fn recall_gives_the_changes_and_moves_the_head() {
    let mut song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let snapshots = take(&snapshots, &song, 2, "Other");
    song.run(&scramble());
    let (snapshots, recall) = snapshots
        .apply(
            &RecallSnapshot {
                scope: None,
                id: s(1),
                only: None,
            },
            song.mix(),
        )
        .expect("allowed");
    assert_eq!(snapshots.head, Some(s(1)));
    song.run(&recall.changes);
    // All of it, but for the send made since, which stays.
    assert_eq!(recall.newer.sends, [SendId(9)]);
    let differ = differences(&song.snapshot(None, None), snapshots.get(s(1)).expect("there"), None);
    assert!(differ.iter().all(|one| one.subject == Subject::Send(SendId(9))), "{differ:?}");
    assert_eq!(
        snapshots
            .apply(
                &RecallSnapshot {
                    scope: None,
                    id: s(9),
                    only: None
                },
                song.mix()
            )
            .map(|_| ()),
        Err(SnapshotError::NoSuchSnapshot { id: s(9) })
    );
}

#[test]
fn update_keeps_the_mix_as_it_stands_in_the_same_scope() {
    let mut song = Song::new();
    let scoped = TakeSnapshot {
        id: s(1),
        name: "Drums".into(),
        scope: Some([t(1)].into()),
        only: Some([Category::Volume].into()),
        parent: None,
    };
    let (snapshots, _) = MixSnapshots::default().apply(&scoped, song.mix()).expect("allowed");
    song.run(&scramble());
    let (snapshots, recall) = snapshots.apply(&UpdateSnapshot { id: s(1) }, song.mix()).expect("allowed");
    assert!(recall.changes.is_empty());
    let updated = snapshots.get(s(1)).expect("there");
    assert_eq!(updated.strips[&t(2)].gain, 2.0);
    assert_eq!(updated.scope, Some([t(1), t(2), t(3)].into()));
    assert_eq!(updated.only, [Category::Volume].into());
    assert_eq!(
        snapshots.apply(&UpdateSnapshot { id: s(4) }, song.mix()).map(|_| ()),
        Err(SnapshotError::NoSuchSnapshot { id: s(4) })
    );
}

#[test]
fn rename_delete_and_move() {
    let song = Song::new();
    let snapshots = [(1, "A"), (2, "B"), (3, "C")]
        .into_iter()
        .fold(MixSnapshots::default(), |snapshots, (id, name)| take(&snapshots, &song, id, name));
    let run = |snapshots: &MixSnapshots, action: SnapshotAction| snapshots.apply(&action, song.mix()).map(|(next, _)| next);
    let renamed = run(
        &snapshots,
        RenameSnapshot {
            id: s(1),
            name: "Rough".into(),
        },
    )
    .expect("allowed");
    assert_eq!(renamed.named("Rough"), Some(s(1)));
    assert_eq!(
        run(
            &snapshots,
            RenameSnapshot {
                id: s(1),
                name: "B".into()
            }
        ),
        Err(SnapshotError::NameTaken)
    );
    assert_eq!(
        run(&snapshots, RenameSnapshot { id: s(1), name: "".into() }),
        Err(SnapshotError::EmptyName)
    );
    assert_eq!(
        run(
            &snapshots,
            RenameSnapshot {
                id: s(8),
                name: "x".into()
            }
        ),
        Err(SnapshotError::NoSuchSnapshot { id: s(8) })
    );
    let moved = run(&snapshots, MoveSnapshot { id: s(3), to: 0 }).expect("allowed");
    assert_eq!(moved.all().map(|(id, _)| id).collect::<Vec<_>>(), [s(3), s(1), s(2)]);
    assert_eq!(
        run(&snapshots, MoveSnapshot { id: s(3), to: 3 }),
        Err(SnapshotError::OutOfRange { to: 3, count: 3 })
    );
    let deleted = run(&snapshots, DeleteSnapshot { id: s(3) }).expect("allowed");
    assert_eq!(deleted.head, None, "the head went");
    assert_eq!(deleted.all().count(), 2);
    let parentless = run(&snapshots, DeleteSnapshot { id: s(1) }).expect("allowed");
    assert_eq!(parentless.get(s(2)).expect("there").parent, None, "its parent went");
    assert_eq!(
        run(&deleted, DeleteSnapshot { id: s(3) }),
        Err(SnapshotError::NoSuchSnapshot { id: s(3) })
    );
}

#[test]
fn compare_toggles_between_a_snapshot_and_the_mix_as_it_was() {
    let mut song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    song.run(&scramble());
    let before = song.clone();
    let (snapshots, a) = snapshots.apply(&CompareSnapshot { id: s(1) }, song.mix()).expect("allowed");
    song.run(&a.changes);
    assert!(
        same(&song.snapshot(None, None), snapshots.get(s(1)).expect("there")),
        "hearing the snapshot"
    );
    assert!(snapshots.comparing.is_some());
    let (snapshots, b) = snapshots.apply(&CompareSnapshot { id: s(1) }, song.mix()).expect("allowed");
    song.run(&b.changes);
    assert!(
        same(&song.snapshot(None, None), &before.snapshot(None, None)),
        "back to the mix as it was"
    );
    assert_eq!(snapshots.comparing, None);
    assert_eq!(
        snapshots.apply(&CompareSnapshot { id: s(5) }, song.mix()).map(|_| ()),
        Err(SnapshotError::NoSuchSnapshot { id: s(5) })
    );
}

/// From one snapshot to another that's about other tracks: only the second
/// is heard, over the mix as it was, and that's what comes back.
#[test]
fn another_snapshot_compared_is_heard_over_the_mix_as_it_was() {
    let of = |id: u64, name: &str, track: u64| TakeSnapshot {
        id: s(id),
        name: name.into(),
        scope: Some([t(track)].into()),
        only: None,
        parent: None,
    };
    let mut song = Song::new();
    let mut snapshots = MixSnapshots::default();
    for take in [of(1, "Kick", 2), of(2, "Bass", 4)] {
        snapshots = snapshots.apply(&take, song.mix()).expect("allowed").0;
    }
    song.run(&scramble());
    let before = song.clone();
    let mut press = |id: u64, song: &mut Song| {
        let (next, recall) = snapshots.apply(&CompareSnapshot { id: s(id) }, song.mix()).expect("allowed");
        song.run(&recall.changes);
        snapshots = next;
    };
    press(1, &mut song);
    press(2, &mut song);
    let (gains, pans) = (
        [2, 4].map(|n| song.mixer.strip(t(n)).gain),
        [2, 4].map(|n| song.mixer.strip(t(n)).pan),
    );
    assert_eq!(
        (gains, pans),
        ([2.0, 1.0], [0.0, 0.0]),
        "the kick as it was, the bass as it was kept"
    );
    press(2, &mut song);
    assert!(same(&song.snapshot(None, None), &before.snapshot(None, None)));
    assert_eq!(snapshots.comparing, None);
}

/// Two snapshots of different parts of the mix, one after the other: what
/// the second changed and the first hadn't stayed changed.
#[test]
fn comparing_another_snapshot_still_ends_at_the_mix_as_it_was() {
    let mut song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Whole");
    let part = TakeSnapshot {
        id: s(2),
        name: "The kick's level".into(),
        scope: Some([t(2)].into()),
        only: Some([Category::Volume].into()),
        parent: None,
    };
    let (snapshots, _) = snapshots.apply(&part, song.mix()).expect("allowed");
    song.run(&scramble());
    let before = song.clone();
    for (first, second) in [(2, 1), (1, 2)] {
        let mut song = before.clone();
        let mut snapshots = snapshots.clone();
        for id in [first, second] {
            let (next, recall) = snapshots.apply(&CompareSnapshot { id: s(id) }, song.mix()).expect("allowed");
            song.run(&recall.changes);
            snapshots = next;
        }
        let kept = snapshots.get(s(second)).expect("there");
        let only: Vec<Category> = kept.only.iter().copied().collect();
        let roots: Option<&[u64]> = if second == 2 { Some(&[2]) } else { None };
        assert!(same(&song.snapshot(roots, Some(&only)), kept), "hearing {second}");
        let (_, recall) = snapshots.apply(&CompareSnapshot { id: s(second) }, song.mix()).expect("allowed");
        song.run(&recall.changes);
        assert!(
            same(&song.snapshot(None, None), &before.snapshot(None, None)),
            "{first}, then {second}, then the mix as it was"
        );
    }
}

/// Ending a compare put everything back, what somebody else had changed
/// while it was heard too.
#[test]
fn what_somebody_changes_while_comparing_stays_when_it_ends() {
    let mut song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let snapshots = take(&snapshots, &song, 2, "The same");
    song.run(&scramble());
    let theirs = [
        Change::Mixer(M::SetVolume {
            id: t(4).into(),
            gain: 0.3,
        }),
        Change::Routing(RoutingAction::SetSendLevel { id: SendId(1), gain: 0.6 }),
        Change::Routing(RoutingAction::AddSend {
            send: Send::to_track(SendId(12), t(4), t(5)),
        }),
        fx(FxAction::SetParameter {
            id: BlockId(1),
            index: 3,
            value: 0.7,
        }),
    ];
    // Ended by itself, and by way of another.
    for heard in [[1].as_slice(), &[1, 2]] {
        let mut song = song.clone();
        let mut expected = song.clone();
        let mut snapshots = snapshots.clone();
        for id in heard {
            let (next, recall) = snapshots.apply(&CompareSnapshot { id: s(*id) }, song.mix()).expect("allowed");
            song.run(&recall.changes);
            snapshots = next;
            if *id == 1 {
                song.run(&theirs);
            }
        }
        let last = s(*heard.last().expect("one"));
        let (_, recall) = snapshots.apply(&CompareSnapshot { id: last }, song.mix()).expect("allowed");
        song.run(&recall.changes);
        expected.run(&theirs);
        let left = differences(&song.snapshot(None, None), &expected.snapshot(None, None), None);
        assert!(left.is_empty(), "ended after {heard:?}: {left:?}");
    }
}

#[test]
fn keep_stores_a_snapshot_as_it_is_and_building_makes_them_again() {
    let song = Song::new();
    let snapshots = take(&take(&MixSnapshots::default(), &song, 1, "A"), &song, 2, "B");
    let built = snapshots.building_actions().iter().fold(MixSnapshots::default(), |built, action| {
        built.apply(action, song.mix()).expect("allowed").0
    });
    assert_eq!(built.all().collect::<Vec<_>>(), snapshots.all().collect::<Vec<_>>());
    assert_eq!(built.head, Some(s(2)));
    let again = KeepSnapshot {
        id: s(1),
        snapshot: snapshots.get(s(1)).expect("there").clone(),
        head: false,
    };
    assert_eq!(
        snapshots.apply(&again, song.mix()).map(|_| ()),
        Err(SnapshotError::SnapshotExists { id: s(1) })
    );
    let same_name = KeepSnapshot {
        id: s(3),
        snapshot: snapshots.get(s(1)).expect("there").clone(),
        head: false,
    };
    assert_eq!(snapshots.apply(&same_name, song.mix()).map(|_| ()), Err(SnapshotError::NameTaken));
}

// ── differences ───────────────────────────────────────────────────────

#[test]
fn differences_name_each_thing_that_differs() {
    let a = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[
        Change::Mixer(M::SetVolume {
            id: t(2).into(),
            gain: 1.0,
        }),
        Change::Routing(RoutingAction::SetSendMute {
            id: SendId(1),
            muted: true,
        }),
        fx(FxAction::SetEffectEnabled {
            id: BlockId(1),
            enabled: false,
        }),
    ]);
    let b = song.snapshot(None, None);
    assert_eq!(
        differences(&a, &b, None),
        [
            Difference {
                category: Category::Volume,
                subject: Subject::Strip(t(2).into())
            },
            Difference {
                category: Category::Sends,
                subject: Subject::Send(SendId(1))
            },
            Difference {
                category: Category::FxEnabled,
                subject: Subject::Effect(BlockId(1))
            },
        ]
    );
    assert_eq!(differences(&a, &b, Some(&[Category::Sends].into())).len(), 1);
    assert!(differences(&a, &a, None).is_empty());
}

#[test]
fn keep_snapshot_reads_track_and_master_effect_ids_in_an_action() {
    let song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let action = snapshots.building_actions().remove(0);
    let mut value = serde_json::to_value(&action).unwrap();
    assert_eq!(value["snapshot"]["fx"]["3"]["chain"], "master");
    assert!(value["snapshot"]["strips"]["2"].is_object());
    assert_eq!(serde_json::from_value::<SnapshotAction>(value.clone()).unwrap(), action);
    let fx = value["snapshot"]["fx"].as_object_mut().unwrap();
    fx.insert("bad".into(), fx["3"].clone());
    assert!(serde_json::from_value::<SnapshotAction>(value).is_err());
}

#[test]
fn json_reads_as_written() {
    let action: SnapshotAction =
        serde_json::from_str(r#"{"action":"recall_snapshot","id":2,"only":["volume","fx_params"]}"#).expect("reads");
    assert_eq!(
        action,
        RecallSnapshot {
            scope: None,
            id: s(2),
            only: Some([Category::Volume, Category::FxParams].into())
        }
    );
    let song = Song::new();
    let snapshots = take(&MixSnapshots::default(), &song, 1, "Rough");
    let json = serde_json::to_string(&snapshots).expect("writes");
    assert_eq!(serde_json::from_str::<MixSnapshots>(&json).expect("reads"), snapshots);
    let change = serde_json::to_string(&Change::Mixer(M::ClearSolo)).expect("writes");
    assert_eq!(change, r#"{"action":"clear_solo"}"#, "a change is the ordinary action as it is");
    assert!(
        serde_json::to_string(&action_schema())
            .expect("writes")
            .contains("compare_snapshot")
    );
}

#[test]
fn from_parts_keeps_a_name_once_and_no_snapshot_without_one() {
    let song = Song::new();
    let named = |name: &str| Snapshot {
        name: name.into(),
        ..song.snapshot(None, None)
    };
    let snapshots = MixSnapshots::from_parts(
        [
            (s(1), named("Verse")),
            (s(2), named("Verse")),
            (s(3), named("  ")),
            (s(4), named("Chorus")),
        ],
        Some(s(2)),
    );
    let kept: Vec<(SnapshotId, String)> = snapshots.all().map(|(id, snapshot)| (id, snapshot.name.clone())).collect();
    assert_eq!(
        kept,
        [(s(1), String::from("Verse")), (s(4), String::from("Chorus"))],
        "as take_snapshot and rename_snapshot refuse them"
    );
    assert_eq!(snapshots.head, None, "the head was the one left out");
}

#[test]
fn a_snapshot_saved_from_slots_loads_with_its_values_by_key() {
    let old = r#"{"chain": {"track": 2}, "name": "EQ", "enabled": true, "params": [{"index": 0, "value": 0.25}, {"index": 3, "value": 0.5}], "state": "eq-state"}"#;
    let read: FxMix = serde_json::from_str(old).unwrap();
    assert_eq!(read.params, BTreeMap::from([("0".into(), 0.25), ("3".into(), 0.5)]));
    let now = Song::new().snapshot(None, None).fx[&BlockId(1)].clone();
    assert_eq!(
        FxMix {
            processor: None,
            wet: None,
            ..now
        },
        read,
        "the same as one taken from the chains now, but for what wasn't kept"
    );
    let again: FxMix = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
    assert_eq!(again, read, "and saved by key");
}

#[test]
fn an_old_snapshot_of_a_delay_puts_its_milliseconds_back() {
    // Taken before a delay opened synced: its sync and notes left out.
    let mut song = Song::new();
    song.run(&[Change::Effects(EffectsAction {
        owner: Chain::Master,
        action: ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: Block::signal("8", "delay"),
            at: None,
        },
    })]);
    let params = |song: &Song| song.effects.block(8).expect("the delay").2.params.clone();
    assert_eq!(params(&song)["3"], 1.0, "a new delay is synced");
    let mut old = song.snapshot(None, Some(&[Category::FxParams]));
    old.fx.get_mut(&BlockId(8)).expect("kept").params = BTreeMap::from([("1".into(), 0.4)]);
    song.recall(&old, None);
    let back = params(&song);
    assert_eq!((back["1"], back["3"], back["4"], back["5"]), (0.4, 0.0, 0.5, 0.5));
}

// ── what a snapshot wasn't heard with ─────────────────────────────────

/// A track sent out of an output of its own since is heard through its
/// folder again, once; a snapshot from before that was kept leaves it.
#[test]
fn a_recall_puts_back_whether_a_track_plays_into_its_folder() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[Change::Routing(RoutingAction::SetParentSend { track: t(2), on: false })]);
    let apart = song.clone();
    let differs = differences(&kept, &song.snapshot(None, None), None);
    assert_eq!(differs.len(), 1);
    assert_eq!(
        (differs[0].category, differs[0].subject),
        (Category::Sends, Subject::Strip(t(2).into()))
    );
    song.recall(&kept, None);
    assert!(song.routing.parent_send(t(2)));
    let mut old = kept;
    old.parents_off = None;
    let mut left = apart.clone();
    left.recall(&old, None);
    assert_eq!(left, apart);
}

/// Moved since into the folder it's sent from, it would feed itself: the
/// rest of the mix is put back.
#[test]
fn a_recall_goes_on_where_a_folder_would_close_a_loop() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[
        Change::Routing(RoutingAction::SetParentSend { track: t(5), on: false }),
        Change::Mixer(M::SetVolume {
            id: t(2).into(),
            gain: 1.0,
        }),
    ]);
    let inside = track::TrackAction::MoveTrack {
        id: t(5),
        to: 4,
        parent: Some(t(4)),
    };
    song.tracks = song.tracks.apply(&inside).expect("into the bass");
    song.recall(&kept, None);
    assert!(!song.routing.parent_send(t(5)), "it can't be");
    assert_eq!(song.mixer.strip(t(2)).gain, 0.5);
}

/// An effect put in since wasn't heard in the kept mix: it's bypassed, and
/// a chain bypassed whole since is on again.
#[test]
fn a_recall_bypasses_the_effects_added_since() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    let on = |owner, action| Change::Effects(EffectsAction { owner, action });
    song.run(&[
        on(
            Chain::Track(t(2)),
            ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: Block::new("9", signal::BlockKind::Signal("gate".into())),
                at: None,
            },
        ),
        on(Chain::Track(t(4)), ChainAction::BypassChain { bypass: true }),
    ]);
    let with = song.snapshot(None, None);
    assert!(!same(&kept, &with));
    assert_eq!(song.recall(&kept, None).switched_off, [BlockId(9)], "and it says which");
    let now = song.snapshot(None, None);
    assert!(!now.fx[&BlockId(9)].enabled);
    assert!(song.recall(&kept, None).switched_off.is_empty(), "it's off already");
    assert!(same(&kept, &now), "it sounds as it did");
    song.recall(&with, None);
    assert!(same(&with, &song.snapshot(None, None)), "and the later mix has it");
}

#[test]
fn a_locks_level_is_recalled_with_it() {
    let mut song = Song::new();
    let id = t(2).into();
    let at = |target_lufs| {
        Change::Mixer(M::SetVolumeLocked {
            id,
            locked: true,
            level: Some(mixer::LockedLevel {
                target_lufs,
                measured_lufs: target_lufs,
                tolerance_lu: 0.1,
            }),
        })
    };
    song.run(&[at(-23.0)]);
    let saved = song.snapshot(None, None);
    song.run(&[at(-18.0)]);
    song.recall(&saved, None);
    assert_eq!(song.mixer.strip(t(2)).locked_level.map(|level| level.target_lufs), Some(-23.0));
}

#[test]
fn volume_lock_is_recalled_with_the_fader_and_only_with_volume() {
    let mut song = Song::new();
    let id = t(2).into();
    let saved = song.snapshot(None, None);
    song.run(&[Change::Mixer(M::SetVolumeLocked {
        id,
        locked: true,
        level: None,
    })]);
    let locked = song.snapshot(None, None);
    song.recall(&saved, Some(&[Category::Pan]));
    assert!(song.mixer.strip(t(2)).volume_locked);
    song.recall(&saved, None);
    assert!(!song.mixer.strip(t(2)).volume_locked);
    song.run(&[
        Change::Mixer(M::SetVolume { id, gain: 0.2 }),
        Change::Mixer(M::SetVolumeLocked {
            id,
            locked: true,
            level: None,
        }),
    ]);
    song.recall(&locked, Some(&[Category::Volume]));
    let track = song.mixer.strip(t(2));
    assert!(track.volume_locked);
    assert_eq!(track.gain, 0.5);
}

#[test]
fn project_copies_share_saved_mixes_and_a_rename_detaches_only_its_own() {
    let song = Song::new();
    let first = take(&MixSnapshots::default(), &song, 1, "Rough");
    let saved = take(&first, &song, 2, "Vocal up");
    let copy = saved.clone();
    assert!(Arc::ptr_eq(&saved.snapshots, &copy.snapshots));
    let rename = RenameSnapshot {
        id: s(1),
        name: "Drums".into(),
    };
    let (changed, _) = copy.apply(&rename, song.mix()).unwrap();
    assert_eq!(saved.named("Rough"), Some(s(1)));
    assert_eq!(changed.named("Drums"), Some(s(1)));
    assert!(Arc::ptr_eq(&saved.snapshots[&s(2)], &changed.snapshots[&s(2)]));
    let json = serde_json::to_value(&changed).unwrap();
    assert_eq!(json["snapshots"]["1"]["name"], "Drums");
    assert_eq!(serde_json::from_value::<MixSnapshots>(json).unwrap(), changed);
}

/// A sampler, its send and its track were taken out of the mix by going back
/// to one kept before them.
#[test]
fn going_back_leaves_what_was_made_since_and_says_what() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    let add = track::TrackAction::AddTrack {
        track: Track::new(t(6), "Sampler"),
    };
    song.tracks = song.tracks.apply(&add).expect("a new track");
    let sampler = |id: &str, owner| {
        Change::Effects(EffectsAction {
            owner,
            action: ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: Block::new(id, signal::BlockKind::Signal("gate".into())),
                at: None,
            },
        })
    };
    // It changes everything, and sends 9 from track 3.
    song.run(&scramble());
    song.run(&[
        sampler("9", Chain::Track(t(2))),
        sampler("10", Chain::Track(t(6))),
        sending(10, 6, 5),
        Change::Mixer(M::SetVolume {
            id: t(6).into(),
            gain: 0.3,
        }),
    ]);
    let since = Newer {
        tracks: [t(6)].to_vec(),
        sends: [SendId(9)].to_vec(),
        effects: [BlockId(9)].to_vec(),
    };
    let back = song.go_back(&kept, None);
    assert_eq!(back.newer, since, "what's on a newer track is told with it");
    assert!(back.switched_off.is_empty() && back.missing.is_empty());
    let (_, _, gate) = song.effects.block(9).expect("the effect");
    assert!(!gate.bypass);
    assert_eq!(song.sent(), [(1, 4, 5), (2, 2, 5), (9, 3, 5), (10, 6, 5)]);
    assert_eq!(song.mixer.strip(t(6)).gain, 0.3);
    // All else is as it was kept: only the newer differ.
    let subjects: BTreeSet<Subject> = differences(&kept, &song.snapshot(None, None), None)
        .into_iter()
        .map(|differs| differs.subject)
        .filter(|subject| *subject != Subject::Strip(t(6).into()))
        .collect();
    assert_eq!(
        subjects,
        [
            Subject::Send(SendId(9)),
            Subject::Send(SendId(10)),
            Subject::Effect(BlockId(9)),
            Subject::Effect(BlockId(10))
        ]
        .into()
    );
    let again = song.go_back(&kept, None);
    assert_eq!((again.changes.len(), again.newer), (0, since), "nothing more to do");
    // Heard as it was, they are off.
    let heard = song.recall(&kept, None);
    assert_eq!(heard.switched_off, [BlockId(9)]);
    assert_eq!(song.sent(), [(1, 4, 5), (2, 2, 5), (10, 6, 5)]);
}

#[test]
fn what_is_newer_is_told_for_the_part_that_is_put_back() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[sending(8, 3, 5)]);
    let newer = |song: &mut Song, only: &[Category]| song.go_back(&kept, Some(only)).newer;
    assert!(
        newer(&mut song, &[Category::Volume]).is_empty(),
        "faders have nothing to do with it"
    );
    assert_eq!(newer(&mut song, &[Category::Sends]).sends, [SendId(8)]);
    assert_eq!(
        newer(&mut song, &[Category::Automation]).sends,
        [SendId(8)],
        "its envelope is its own"
    );
}

/// Beside the one put back it would be twice as loud.
#[test]
fn a_send_made_again_is_the_one_it_was() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[
        unsent(1),
        sending(7, 4, 5),
        Change::Routing(RoutingAction::SetSendLevel { id: SendId(7), gain: 0.1 }),
    ]);
    let back = song.go_back(&kept, None);
    assert!(back.newer.is_empty());
    assert_eq!(back.renumbered, [(SendId(1), SendId(7))].into());
    assert_eq!(song.sent(), [(2, 2, 5), (7, 4, 5)]);
    assert_eq!(song.routing.send(SendId(7)).expect("there").gain, 1.0);
}

#[test]
fn a_kept_send_whose_number_a_newer_one_has_is_put_back_beside_it() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[unsent(1), sending(1, 4, 3)]);
    let back = song.go_back(&kept, None);
    assert_eq!(back.newer.sends, [SendId(1)]);
    assert_eq!(song.sent(), [(1, 4, 3), (2, 2, 5), (3, 4, 5)]);
    assert_eq!(back.renumbered, [(SendId(1), SendId(3))].into());
    assert_eq!(song.go_back(&kept, None).changes, []);
}

/// A track's output is a setting it had: put back, unless it goes to a
/// track made since, where it's heard once.
#[test]
fn a_tracks_output_is_put_back_unless_it_goes_to_a_newer_bus() {
    let kept = Song::new().snapshot(None, None);
    let put_on = |song: &mut Song, to: u64| {
        let mut send = Send::to_track(SendId(8), t(3), t(to));
        send.output = Some(true);
        song.run(&[
            Change::Routing(RoutingAction::SetParentSend { track: t(3), on: false }),
            Change::Routing(RoutingAction::AddSend { send }),
        ]);
    };
    let mut song = Song::new();
    put_on(&mut song, 5);
    assert!(song.go_back(&kept, None).newer.is_empty());
    assert_eq!(song.sent(), Song::new().sent());
    assert!(song.routing.parent_send(t(3)));

    let mut song = Song::new();
    let add = track::TrackAction::AddTrack {
        track: Track::new(t(6), "Snare bus"),
    };
    song.tracks = song.tracks.apply(&add).expect("a new track");
    put_on(&mut song, 6);
    assert_eq!(song.go_back(&kept, None).newer.sends, [SendId(8)]);
    assert_eq!(song.sent(), [(1, 4, 5), (2, 2, 5), (8, 3, 6)]);
    assert!(!song.routing.parent_send(t(3)), "into its folder too, it's heard twice");
}

#[test]
fn a_kept_send_that_would_now_close_a_loop_is_missing_and_the_rest_is_put_back() {
    let kept = Song::new().snapshot(None, None);
    let mut song = Song::new();
    song.run(&[
        unsent(1),
        sending(8, 5, 4),
        Change::Mixer(M::SetVolume {
            id: t(2).into(),
            gain: 1.0,
        }),
    ]);
    let back = song.go_back(&kept, None);
    assert_eq!(
        (back.newer.sends, back.missing),
        ([SendId(8)].to_vec(), [Missing::Send(SendId(1))].to_vec())
    );
    assert_eq!(song.mixer.strip(t(2)).gain, 0.5);
}

#[test]
fn recall_while_comparing_starts_from_ones_own_mix() {
    for only in [None, Some([Category::Volume].into())] {
        let mut song = Song::new();
        let saved = take(&MixSnapshots::default(), &song, 1, "First");
        song.run(&[
            sending(9, 3, 5),
            Change::Mixer(M::SetVolume {
                id: t(2).into(),
                gain: 0.8,
            }),
        ]);
        let (hearing, listen) = saved.apply(&CompareSnapshot { id: s(1) }, song.mix()).unwrap();
        song.run(&listen.changes);
        assert!(song.routing.send(SendId(9)).is_none());
        let (back, restore) = hearing
            .apply(
                &RecallSnapshot {
                    id: s(1),
                    only,
                    scope: None,
                },
                song.mix(),
            )
            .unwrap();
        song.run(&restore.changes);
        assert!(back.comparing.is_none());
        assert_eq!(song.mixer.strip(t(2)).gain, 0.5);
        assert_eq!(song.sent(), [(1, 4, 5), (2, 2, 5), (9, 3, 5)]);
    }
}

#[test]
fn a_deleted_bus_does_not_silence_the_track_that_went_to_it() {
    let mut song = Song::new();
    let mut bus = Send::to_track(SendId(8), t(3), t(5));
    bus.output = Some(true);
    song.run(&[
        Change::Routing(RoutingAction::AddSend { send: bus }),
        Change::Routing(RoutingAction::SetParentSend { track: t(3), on: false }),
    ]);
    let kept = song.snapshot(None, None);
    song.routing = Routing::default();
    song.tracks = song.tracks.apply(&track::TrackAction::RemoveTrack { id: t(5) }).unwrap();
    let back = song.go_back(&kept, None);
    assert!(back.missing.contains(&Missing::Send(SendId(8))));
    assert!(song.routing.parent_send(t(3)));
}

#[test]
fn a_send_remade_with_another_kept_sends_number_is_heard_once() {
    let mut song = Song::new();
    song.run(&[sending(10, 3, 4), sending(11, 3, 5)]);
    let kept = song.snapshot(None, None);
    song.run(&[unsent(10), unsent(11), sending(10, 3, 5)]);
    let back = song.go_back(&kept, None);
    assert!(back.newer.sends.is_empty());
    assert_eq!(back.renumbered.get(&SendId(11)), Some(&SendId(10)));
    assert_eq!(song.sent().len(), 4);
    assert_eq!(song.sent().iter().filter(|(_, from, to)| (*from, *to) == (3, 5)).count(), 1);
    assert_eq!(song.go_back(&kept, None).changes, []);
}

#[test]
fn an_old_snapshot_without_parent_settings_still_leaves_a_way_out() {
    let mut song = Song::new();
    let mut kept = song.snapshot(None, None);
    kept.parents_off = None;
    let mut output = Send::to_track(SendId(8), t(3), t(5));
    output.output = Some(true);
    song.run(&[
        Change::Routing(RoutingAction::AddSend { send: output }),
        Change::Routing(RoutingAction::SetParentSend { track: t(3), on: false }),
    ]);
    song.go_back(&kept, None);
    assert!(song.routing.parent_send(t(3)));
    assert!(song.routing.send(SendId(8)).is_none());
}

#[test]
fn a_deleted_return_whose_number_is_now_an_output_does_not_double_the_track() {
    let mut song = Song::new();
    song.run(&[sending(10, 3, 5)]);
    let kept = song.snapshot(None, None);
    song.routing = Routing::default();
    song.tracks = song.tracks.apply(&track::TrackAction::RemoveTrack { id: t(5) }).unwrap();
    let mut output = Send::to_track(SendId(10), t(3), t(4));
    output.output = Some(true);
    song.run(&[
        Change::Routing(RoutingAction::AddSend { send: output }),
        Change::Routing(RoutingAction::SetParentSend { track: t(3), on: false }),
    ]);
    let back = song.go_back(&kept, None);
    assert!(back.missing.contains(&Missing::Send(SendId(10))));
    assert!(song.routing.parent_send(t(3)));
    assert!(song.routing.send(SendId(10)).is_none());
}

// ── snapshots placed in the song ──────────────────────────────────────

fn place(id: u64, at: f64, glide: f64) -> SnapshotAction {
    SnapshotAction::PlaceSnapshot { id: s(id), at, glide }
}

#[test]
fn a_snapshot_is_placed_moved_and_taken_away() {
    let song = Song::new();
    let one = take(&take(&MixSnapshots::default(), &song, 1, "Verse"), &song, 2, "Chorus");
    let run = |on: &MixSnapshots, action: SnapshotAction| on.apply(&action, song.mix()).map(|(next, _)| next);
    let places = |on: &MixSnapshots| on.placed().iter().map(|(p, id)| (p.at, p.glide, id.0)).collect::<Vec<_>>();

    let placed = run(&run(&one, place(2, 8.0, 0.5)).unwrap(), place(1, 4.0, 0.0)).unwrap();
    assert_eq!(places(&placed), [(4.0, 0.0, 1), (8.0, 0.5, 2)]);
    let again = run(&placed, place(1, 16.0, 1.0)).unwrap();
    assert_eq!(places(&again).len(), 3, "one snapshot goes to as many places as it's asked");

    assert_eq!(
        run(&one, place(9, 1.0, 0.0)).unwrap_err(),
        SnapshotError::NoSuchSnapshot { id: s(9) }
    );
    assert_eq!(run(&placed, place(1, 8.0, 0.0)).unwrap_err(), SnapshotError::PlaceTaken { at: 8.0 });
    assert_eq!(
        run(&placed, place(1, -1.0, 0.0)).unwrap_err(),
        SnapshotError::BadPlace { at: -1.0, glide: 0.0 }
    );
    let to = |at, to, glide| SnapshotAction::MovePlacedSnapshot { at, to, glide };
    assert_eq!(run(&placed, to(8.0, 4.0, None)).unwrap_err(), SnapshotError::PlaceTaken { at: 4.0 });
    assert_eq!(
        run(&placed, to(5.0, 6.0, None)).unwrap_err(),
        SnapshotError::NothingPlaced { at: 5.0 }
    );
    assert_eq!(places(&run(&placed, to(8.0, 2.0, None)).unwrap()), [(2.0, 0.5, 2), (4.0, 0.0, 1)]);
    assert_eq!(
        places(&run(&placed, to(8.0, 8.0, Some(2.0))).unwrap()),
        [(4.0, 0.0, 1), (8.0, 2.0, 2)]
    );

    let fewer = run(&placed, SnapshotAction::RemovePlacedSnapshot { at: 4.0 }).unwrap();
    assert_eq!(places(&fewer), [(8.0, 0.5, 2)]);
    // Taken again or updated it keeps its places; deleted, they go.
    assert_eq!(places(&run(&fewer, UpdateSnapshot { id: s(2) }).unwrap()), places(&fewer));
    assert_eq!(places(&take(&fewer, &song, 3, "Chorus")), [(8.0, 0.5, 3)]);
    assert_eq!(places(&run(&fewer, DeleteSnapshot { id: s(2) }).unwrap()), []);
}

#[test]
fn a_placed_snapshot_glides_from_where_the_control_is() {
    let song = Song::new();
    let track = StripId::Track(t(1));
    let mut snapshots = take(&MixSnapshots::default(), &song, 1, "Quiet");
    let mut quiet = snapshots.get(s(1)).unwrap().clone();
    quiet.strips.get_mut(&t(1)).unwrap().gain = 0.2;
    quiet.name = "Quieter".into();
    let keep = |snapshot, id| KeepSnapshot {
        id: s(id),
        snapshot,
        head: false,
    };
    snapshots = snapshots.apply(&keep(quiet.clone(), 2), song.mix()).unwrap().0;
    (quiet.name, quiet.only) = ("Pans".into(), [Category::Pan].into());
    snapshots = snapshots.apply(&keep(quiet, 3), song.mix()).unwrap().0;
    assert_eq!(snapshots.placed_curve(Control::Volume(track), 1.0), None);

    let placed = |action| snapshots.apply(&action, song.mix()).unwrap().0;
    let curve = placed(place(2, 4.0, 2.0)).placed_curve(Control::Volume(track), 1.0).unwrap();
    let at = |t| (curve::value_at(&curve, t).unwrap() * 1e9).round() / 1e9;
    assert_eq!([at(0.0), at(4.0), at(5.0), at(6.0), at(60.0)], [1.0, 1.0, 0.6, 0.2, 0.2]);
    // One that doesn't keep the control leaves it alone.
    assert_eq!(placed(place(3, 4.0, 2.0)).placed_curve(Control::Volume(track), 1.0), None);
    // Gone to while still on its way to the one before: from where it is.
    let own = snapshots.get(s(1)).unwrap().strips[&t(1)].gain;
    let both = placed(place(2, 4.0, 2.0)).apply(&place(1, 5.0, 1.0), song.mix()).unwrap().0;
    let curve = both.placed_curve(Control::Volume(track), 1.0).unwrap();
    let at = |t| (curve::value_at(&curve, t).unwrap() * 1e9).round() / 1e9;
    assert_eq!([at(4.0), at(5.0)], [1.0, 0.6]);
    assert!((at(6.0) - own).abs() < 1e-9);
}

#[test]
fn a_snapshot_leaves_what_is_safe_and_changes_the_rest() {
    let mut song = Song::new();
    let mut snapshots = take(&MixSnapshots::default(), &song, 1, "A");
    let safe = |strips: &[StripId], only: &[Category]| SetRecallSafe {
        strips: strips.iter().copied().collect(),
        only: only.iter().copied().collect(),
    };
    let kick = StripId::Track(t(2));
    let mut run = |snapshots: &mut MixSnapshots, song: &Song, action| *snapshots = snapshots.apply(&action, song.mix()).unwrap().0;
    run(
        &mut snapshots,
        &song,
        safe(&[kick], &[Category::Volume, Category::Sends, Category::FxParams]),
    );
    assert!(snapshots.is_safe(kick, Category::FxState), "all about its effects, or none");
    assert_eq!(
        snapshots.apply(&safe(&[t(9).into()], &[Category::Pan]), song.mix()).unwrap_err(),
        SnapshotError::NoSuchTrack { track: t(9) }
    );
    song.run(&[
        Change::Mixer(M::SetVolume { id: kick, gain: 0.1 }),
        Change::Mixer(M::SetPan { id: kick, pan: 0.7 }),
        Change::Mixer(M::SetVolume {
            id: t(3).into(),
            gain: 0.1,
        }),
        Change::Routing(RoutingAction::RemoveSend { id: SendId(2) }),
        Change::Routing(RoutingAction::SetSendLevel { id: SendId(1), gain: 0.3 }),
        fx(FxAction::SetEffectEnabled {
            id: BlockId(1),
            enabled: false,
        }),
        fx(FxAction::SetEffectEnabled {
            id: BlockId(2),
            enabled: false,
        }),
    ]);
    let left = song.clone();
    let bypassed = |song: &Song, id: u64| song.effects.block(id).unwrap().2.bypass;
    let as_kept = |song: &Song| {
        assert_eq!(song.mixer.strip(t(2)).gain, 0.1, "safe");
        assert_eq!(song.mixer.strip(t(2)).pan, 0.0, "the rest of the strip goes back");
        assert_eq!(song.mixer.strip(t(3)).gain, 1.0, "another strip's isn't safe");
        assert!(song.routing.send(SendId(2)).is_none(), "its send stays off");
        assert_eq!(song.routing.send(SendId(1)).unwrap().gain, 1.0);
        assert_eq!([bypassed(song, 1), bypassed(song, 2)], [true, false]);
    };

    let recall = RecallSnapshot {
        id: s(1),
        scope: None,
        only: None,
    };
    let (_, back) = snapshots.apply(&recall, song.mix()).unwrap();
    song.run(&back.changes);
    as_kept(&song);

    // Compared, and back.
    let mut song = left.clone();
    let (comparing, heard) = snapshots.apply(&CompareSnapshot { id: s(1) }, song.mix()).unwrap();
    song.run(&heard.changes);
    as_kept(&song);
    let (_, ended) = comparing.apply(&CompareSnapshot { id: s(1) }, song.mix()).unwrap();
    song.run(&ended.changes);
    assert_eq!(song.mixer, left.mixer);
    assert_eq!(song.routing, left.routing);
    assert_eq!(song.effects, left.effects);

    // The song built again has them; let go of, or its track gone, none.
    let built = snapshots
        .building_actions()
        .iter()
        .fold(MixSnapshots::default(), |built, action| built.apply(action, left.mix()).unwrap().0);
    assert_eq!(built, snapshots);
    assert_eq!(snapshots.clone().without_track(t(2)).safes(), []);
    run(&mut snapshots, &left, safe(&[kick], &[]));
    assert_eq!(snapshots.safes(), []);
    let mut song = left;
    let (_, back) = snapshots.apply(&recall, song.mix()).unwrap();
    song.run(&back.changes);
    assert_eq!(song.mixer.strip(t(2)).gain, 0.5);
}
